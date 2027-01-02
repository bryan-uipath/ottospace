//! Shell half of remote devices' dev transport (`remote` flag; `ottospace_core::model::remote`):
//! the token, the addresses to listen on, the listener kept to the settings, and each device's
//! request answered from the model and the terminals. The core decides; this serves.

use std::fs::{self, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::features::Feature;
use ottospace_core::model::remote::{Grants, Refused, ToolCalls};
use ottospace_core::{Action, Effect, Origin, compose, settings};
use ottospace_remote::server::{Ask, Call, Config, Reply, Server};
use serde_json::{Value, json};

use crate::collect::random_hex;
use crate::{Workspace, config, event_log, tags};

mod changes;
pub(crate) mod say;
mod voice;

/// How often the interfaces' addresses are read again: a new Wi-Fi address moves the listener.
const ADDRESSES_EVERY: Duration = Duration::from_secs(5);

/// The listener while the flag is on, kept to the settings.
#[derive(Default)]
pub(crate) struct Listener {
    running: Option<Running>,
    /// The addresses it last failed to start on (loopback's port in use): tried again at the next read.
    failed: Option<Vec<SocketAddr>>,
    /// The addresses wanted, and when they were read.
    read: Option<(Instant, Vec<SocketAddr>)>,
    /// New tasks waiting on the tags reader (`Ask::NewTask`): its call number, and the device's call.
    filing: Vec<(u64, Call)>,
    /// The tasks whose changes a device read (`changes`).
    changes: changes::Watch,
}

struct Running {
    server: Server,
    calls: Receiver<Call>,
    /// Its token: never in a reply.
    token: String,
    /// The addresses wanted, and whether one of them did not bind (tried again at each read).
    addrs: Vec<SocketAddr>,
    missing: bool,
    control: bool,
}

/// The token's file: `<home>/remote/token`, the owner's alone.
fn token_path(home: &Path) -> PathBuf {
    home.join("remote").join("token")
}

/// The token in `path`, if it is a whole one. A pipe there is none, and no wait.
fn kept(path: &Path) -> Option<String> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut token = String::new();
    file.take(1_024).read_to_string(&mut token).ok()?;
    let token = token.trim();
    (token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())).then(|| token.to_string())
}

/// The token, made once: 32 random bytes as hex. The folder is 0700, the file 0600. The app and
/// `ottospace remote` may both make it at once: the first file linked in place wins, the other reads it.
pub(crate) fn token(home: &Path) -> io::Result<String> {
    let path = token_path(home);
    let read = || kept(&path);
    if let Some(token) = read() {
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        return Ok(token);
    }
    let dir = path.parent().unwrap_or(home);
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    // A file there is broken (no token in it): it goes, unless one was linked in since. A token
    // is only ever linked in whole, so a valid one is never replaced.
    if path.exists() {
        if let Some(token) = read() {
            return Ok(token);
        }
        match fs::remove_file(&path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
    }
    // Written whole beside it, then linked in: never a half-written token to read.
    let token = random_hex(32)?;
    static DRAFTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = DRAFTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let draft = dir.join(format!(".token.{}.{n}.tmp", std::process::id()));
    let _ = fs::remove_file(&draft);
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&draft)?;
    file.write_all(format!("{token}\n").as_bytes())?;
    let linked = fs::hard_link(&draft, &path);
    let _ = fs::remove_file(&draft);
    match linked {
        Ok(()) => Ok(token),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => read().ok_or(err),
        Err(err) => Err(err),
    }
}

/// Loopback and each named interface's IPv4 addresses, on `port`. An interface that is down or
/// unknown gives none.
fn addresses(remote: &settings::Remote) -> Vec<SocketAddr> {
    addresses_on(remote.port(), &remote.interfaces)
}

/// Loopback and `interfaces`' IPv4 addresses on `port`: remote devices' listener's.
pub(crate) fn addresses_on(port: u16, interfaces: &[String]) -> Vec<SocketAddr> {
    let mut addrs = vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)];
    for (name, ip) in interface_ips() {
        if interfaces.contains(&name) && !ip.is_loopback() {
            addrs.push(SocketAddr::new(IpAddr::V4(ip), port));
        }
    }
    addrs.dedup();
    addrs
}

/// Every up interface's IPv4 addresses, by name (`getifaddrs`).
pub(crate) fn interface_ips() -> Vec<(String, Ipv4Addr)> {
    let mut found = Vec::new();
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `first` with a list freed below; each entry is read before then.
    unsafe {
        if libc::getifaddrs(&mut first) != 0 {
            return found;
        }
        let mut at = first;
        while let Some(entry) = at.as_ref() {
            let up = entry.ifa_flags & libc::IFF_UP as u32 != 0;
            if up && !entry.ifa_addr.is_null() && (*entry.ifa_addr).sa_family as i32 == libc::AF_INET {
                let addr = &*(entry.ifa_addr as *const libc::sockaddr_in);
                let name = std::ffi::CStr::from_ptr(entry.ifa_name).to_string_lossy().into_owned();
                found.push((name, Ipv4Addr::from(u32::from_be(addr.sin_addr.s_addr))));
            }
            at = entry.ifa_next;
        }
        libc::freeifaddrs(first);
    }
    found
}

/// The URLs a device reaches, one an address: `http://192.168.1.20:7878/v1/<token>/`.
pub(crate) fn urls(addrs: &[SocketAddr], token: &str) -> Vec<String> {
    addrs.iter().map(|addr| format!("http://{addr}/v1/{token}/")).collect()
}

/// `ottospace remote`: the token and where a device reaches it. The owner's own terminal only.
pub(crate) fn print_info() -> i32 {
    let Some(home) = config::get().home.as_deref() else {
        eprintln!("ottospace remote: no home folder (OTTOSPACE_HOME or ~/.ottospace)");
        return 1;
    };
    let token = match token(home) {
        Ok(token) => token,
        Err(err) => {
            eprintln!("ottospace remote: the token: {err}");
            return 1;
        }
    };
    let settings = config::live();
    let remote = settings.remote.clone().unwrap_or_default();
    let on = settings.features().on(Feature::Remote);
    println!("remote flag: {}", if on { "on" } else { "off (Settings → Experimental → remote)" });
    println!("control (type into terminals): {}", remote.control.unwrap_or(false));
    println!("token: {token}");
    println!("URLs (each also the phone's page, in a browser on the same network):");
    for url in urls(&addresses(&remote), &token) {
        println!("{url}");
    }
    0
}

impl Listener {
    /// Starts, moves or stops the listener to match `wanted` (`None`: the flag is off). An address
    /// that moved is bound again, the others left as they are; one that failed is tried again at
    /// the next read of the addresses.
    fn keep_to(&mut self, wanted: Option<&settings::Remote>) {
        let Some(remote) = wanted else {
            (self.running, self.failed, self.read) = (None, None, None);
            self.filing.clear();
            self.changes = Default::default();
            return;
        };
        let stale = self.read.as_ref().is_none_or(|(at, _)| at.elapsed() >= ADDRESSES_EVERY);
        if stale {
            self.read = Some((Instant::now(), addresses(remote)));
        }
        let addrs = self.read.as_ref().map(|(_, addrs)| addrs.clone()).unwrap_or_default();
        let control = remote.control.unwrap_or(false);
        if let Some(running) = self.running.as_mut() {
            let moved = running.addrs != addrs || (stale && running.missing);
            if moved {
                let failed = running.server.rebind(&addrs);
                (running.addrs, running.missing) = (addrs, !failed.is_empty());
                logged(running, &failed, remote.port());
            }
            running.control = control;
            return;
        }
        if !stale && self.failed.as_ref() == Some(&addrs) {
            return;
        }
        let Some(home) = config::get().home.as_deref() else { return };
        match Self::start(home, addrs.clone(), control) {
            Ok((running, failed)) => {
                logged(&running, &failed, remote.port());
                (self.running, self.failed) = (Some(running), None);
            }
            Err(err) => {
                eprintln!("remote: not listening: {err}");
                event_log::event("remote_failed", json!({ "error": format!("{:?}", err.kind()) }));
                self.failed = Some(addrs);
            }
        }
    }

    /// On loopback first (`addresses` gives it first), then the rest as they bind.
    fn start(
        home: &Path,
        addrs: Vec<SocketAddr>,
        control: bool,
    ) -> io::Result<(Running, Vec<(SocketAddr, io::Error)>)> {
        let token = token(home)?;
        let config = Config {
            addrs: addrs.iter().take(1).copied().collect(),
            token: token.clone(),
            epoch: random_hex(8)?,
            transcribe: voice::transcriber(),
        };
        let (calls, received) = channel();
        // The ticker's look for changes is routine: it must not keep the loop at full rate.
        let wake = |routine| if routine { ottospace_mac::wake::nudge() } else { ottospace_mac::wake::post() };
        let mut server = Server::start(config, calls, wake)?;
        let failed = server.rebind(&addrs);
        let missing = !failed.is_empty();
        Ok((Running { server, calls: received, token, addrs, missing, control }, failed))
    }

    fn grants(&self) -> Grants {
        let control = self.running.as_ref().is_some_and(|running| running.control);
        Grants { read: true, answer: true, start: true, control }
    }

    /// `reply` to a device, through the one gate every reply and pushed screen passes: no live
    /// pass (`pass::hide`, as the control socket's) and never the token.
    fn answer(&self, to: &Sender<Reply>, reply: Reply) {
        let token = self.running.as_ref().map_or("", |running| running.token.as_str());
        let _ = to.send(sealed(reply, token));
    }

    /// The token to hide (`hidden`); empty: none. Off, the one in `home` opens it once on again.
    pub(crate) fn secret(&self, home: Option<&Path>) -> String {
        let running = self.running.as_ref().map(|running| running.token.clone());
        running.or_else(|| kept(&token_path(home?))).unwrap_or_default()
    }

    /// `secret`, read where it is asked for.
    pub(crate) fn secret_later(&self, home: Option<PathBuf>) -> Box<dyn Fn() -> String + Send> {
        let running = self.running.as_ref().map(|running| running.token.clone());
        Box::new(move || {
            let of_file = || kept(&token_path(home.as_deref()?));
            running.clone().or_else(of_file).unwrap_or_default()
        })
    }

    /// A device waits for a new task's line to be read: the loop keeps looking (`Workspace::load`).
    pub(crate) fn filing(&self) -> bool {
        !self.filing.is_empty()
    }

    /// The device's call waiting on the reader's call `call`, if one is: its new task's line was read.
    pub(crate) fn filed(&mut self, call: u64) -> Option<Call> {
        let at = self.filing.iter().position(|(number, _)| *number == call)?;
        Some(self.filing.remove(at).1)
    }
}

/// The listener's addresses in the event log: how many, the port, and how many did not bind.
fn logged(running: &Running, failed: &[(SocketAddr, io::Error)], port: u16) {
    let (addresses, control) = (running.server.addrs().len(), running.control);
    let missing = failed.len();
    event_log::event(
        "remote_listening",
        json!({ "addresses": addresses, "port": port, "control": control, "missing": missing }),
    );
    for (_, err) in failed {
        eprintln!("remote: an address did not bind: {err}");
    }
}

/// `text` with every live pass and `token` as `HIDDEN`.
pub(crate) fn hidden(text: &str, token: &str) -> String {
    let hidden = crate::pass::hide(text);
    match token.is_empty() {
        true => hidden.into_owned(),
        false => hidden.replace(token, crate::pass::HIDDEN),
    }
}

/// A `tools` row's calls as a device reads them: hidden in the whole output, then cut. A pass
/// the cut crossed would pass the replies' gate, which finds whole ones.
fn cut_calls(mut calls: ToolCalls, token: &str) -> ToolCalls {
    for output in calls.calls.iter_mut().filter_map(|call| call.output.as_mut()) {
        *output = hidden(output, token);
    }
    calls.cut();
    calls
}

/// `reply` with every live pass and `token` as `HIDDEN`: in a conversation, a title, a draft, a screen.
fn sealed(reply: Reply, token: &str) -> Reply {
    let Reply::Json(status, body) = reply else { return reply };
    let text = body.to_string();
    let hidden = hidden(&text, token);
    if hidden == text {
        return Reply::Json(status, body);
    }
    // Hex in, `[hidden]` out: the JSON stays JSON.
    Reply::Json(status, serde_json::from_str(&hidden).unwrap_or_else(|_| json!({ "error": "hidden" })))
}

fn ok(body: Value) -> Reply {
    Reply::Json(200, body)
}

fn said(status: u16, error: &str) -> Reply {
    Reply::Json(status, json!({ "error": error }))
}

fn refused(why: Refused) -> Reply {
    match why {
        Refused::NotFound => said(404, "not found"),
        Refused::Stale => said(409, "stale: the card is no longer the one asked"),
        Refused::Invalid => said(422, "the answers do not fit the card's questions"),
        Refused::Empty => said(400, "no text"),
        Refused::Terminal => said(409, "its conversation runs in a terminal: type there"),
        Refused::NoAgent => said(409, "its agent cannot start here: its session is at work elsewhere"),
        Refused::NoWorktree => said(409, "its new worktree cannot be made: change where it starts on the Mac"),
        Refused::Stopping => said(409, "its agent is stopping: ask again once it has"),
        Refused::Full => said(409, "its queue is full"),
        Refused::Done => said(409, "the task is done: open it on the Mac to go on"),
        Refused::Timed => said(409, "the task starts at its time: change it on the Mac"),
        Refused::Idle => said(409, "no turn runs"),
        Refused::Unqueued => said(409, "nothing to send now: no queue, a card waits, or its agent does not run"),
        Refused::Unasked => {
            said(403, "its agent asks nothing: only a device with control tells it what to do (remote.control)")
        }
    }
}

/// At quit: the kept router ends with the app.
pub(crate) fn quit() {
    say::quit();
}

impl Workspace {
    /// Each frame: the listener kept to the flag and settings, and the devices' requests answered.
    pub(crate) fn serve_remote(&mut self, window: &Window, cx: &mut Context<Self>) {
        let settings = config::live();
        let wanted = settings.remote.clone().unwrap_or_default();
        self.remote.keep_to(self.on(Feature::Remote).then_some(&wanted));
        // Wanted by Ask's says (`ask_warm`) and a listener's.
        say::sweep(true, self.remote.running.is_some());
        let calls: Vec<Call> = self.remote.running.iter().flat_map(|running| running.calls.try_iter()).collect();
        // One the device gave up on is not carried out late (`Call::expired`).
        for call in calls.into_iter().filter(|call| !call.expired()) {
            match call.ask {
                Ask::NewTask { .. } => self.remote_file(call),
                Ask::TaskChanges(_) | Ask::TaskChangesFile { .. } => self.remote_changes(call),
                Ask::Say { .. } => self.remote_say(call, window, cx),
                ask => {
                    let reply = self.remote_reply(ask, window, cx);
                    self.remote.answer(&call.reply, reply);
                }
            }
        }
    }

    /// A device's new task: its line (`>repo` first, if it names one) read by the tags reader as
    /// the new-task box's is; filed when the read comes back (`remote_filed`).
    fn remote_file(&mut self, call: Call) {
        let Ask::NewTask { text, repo } = &call.ask else { return };
        let (text, repo) = (text.clone(), repo.clone());
        // A repository cloned since the last scan is named, as the socket's `task_new` reads it.
        self.model.update(Action::SetRepos { repos: crate::repos::scan() }.sent_by(Origin::System));
        let repos = self.model.remote_repos();
        let refusal = match (&repo, &self.tags) {
            _ if text.trim().is_empty() => Some(said(400, "no text")),
            (Some(name), _) if !repos.iter().any(|n| n.eq_ignore_ascii_case(name)) => {
                Some(said(422, "no repository of that name: `GET tasks` lists them under `repos`"))
            }
            (_, None) => Some(said(503, "tags cannot be read: the reader did not start")),
            _ => None,
        };
        if let Some(refusal) = refusal {
            return self.remote.answer(&call.reply, refusal);
        }
        let line = match repo {
            Some(name) => format!(">{} {text}", compose::escape(&name)),
            None => text,
        };
        self.calls += 1;
        let job = tags::Job { call: self.calls, repo: self.model.draft_repo(&line), line, typing: None, names: true };
        if let Some(reader) = &self.tags {
            reader.ask(job);
            self.remote.filing.push((self.calls, call));
        }
    }

    /// The reader's answer for a device's new task: filed and started, as the box does. Its id
    /// is the reply; a line with no title files nothing.
    pub(crate) fn remote_filed(
        &mut self,
        reply: Sender<Reply>,
        line: String,
        known: compose::Known,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.model.tasks.list.len();
        self.dispatch(Action::RemoteTask { line, known }, Origin::Remote(self.remote.grants()), window, cx);
        let filed = match self.model.tasks.list.get(before) {
            Some(task) => ok(json!({ "task": task.id })),
            None => said(422, "the text has no title"),
        };
        self.remote.answer(&reply, filed);
    }

    fn remote_reply(&mut self, ask: Ask, window: &Window, cx: &mut Context<Self>) -> Reply {
        let grants = self.remote.grants();
        let model = &self.model;
        match ask {
            Ask::Machine => ok(json!({ "grants": {
                "read": grants.read, "answer": grants.answer, "start": grants.start, "control": grants.control
            } })),
            // The names a new task's `repo` takes, as the box's `>` picker lists them.
            Ask::Tasks => ok(json!({ "tasks": model.remote_tasks(), "repos": model.remote_repos() })),
            Ask::Cards => ok(json!({ "cards": model.remote_cards() })),
            Ask::Status => ok(json!(model.remote_status(&self.status_usage))),
            // As read for the Repos section: the device's read runs no gh.
            Ask::Prs => ok(json!({ "repos": model.remote_prs() })),
            Ask::Agents => ok(json!({ "agents": model.remote_agents() })),
            Ask::Routines => {
                // Followed: their folder is read, the section open or not (`Model::remote_routines_followed`).
                self.dispatch(Action::RemoteRoutines, Origin::Remote(grants), window, cx);
                ok(json!(self.model.remote_routines()))
            }
            Ask::Conversation(task) => {
                model.remote_conversation(task).map_or(refused(Refused::NotFound), |c| ok(json!(c)))
            }
            Ask::ToolCalls { task, group } => {
                let token = self.remote.running.as_ref().map_or("", |running| running.token.as_str());
                let calls = model.remote_tool_calls(task, group).map(|calls| cut_calls(calls, token));
                calls.map_or(refused(Refused::NotFound), |calls| ok(json!(calls)))
            }
            Ask::Workspace(task) => self.remote_workspace(task).map_or(refused(Refused::NotFound), ok),
            Ask::City(task) => {
                // Followed: its checkout is read, on show or not (`Model::remote_city_dirs`).
                self.dispatch(Action::RemoteCity { task }, Origin::Remote(grants), window, cx);
                let model = &self.model;
                let plan = model.remote_city_dir(task).and_then(|dir| self.city.plan(dir));
                model.remote_city(task, plan.map(|plan| &**plan)).map_or(refused(Refused::NotFound), |c| ok(json!(c)))
            }
            Ask::Terminal(pane) => match model.remote_input_check(pane).ok().and_then(|()| self.terminals.get(&pane)) {
                Some(terminal) => {
                    let mut screen = terminal.remote_screen();
                    screen["pane"] = pane.into();
                    ok(screen)
                }
                None => refused(Refused::NotFound),
            },
            Ask::Answer { .. } | Ask::Message { .. } | Ask::Stop(_) | Ask::QueueSend(_) | Ask::Snooze { .. }
                if !grants.answer =>
            {
                said(403, "this device may not answer")
            }
            Ask::Answer { task, ticket, run, answers } => {
                if let Err(why) = model.remote_answer_check(task, ticket, run, &answers) {
                    return refused(why);
                }
                // Checked again as it is carried out (a tick may come first): what it did is the reply.
                let answer = Action::RemoteAnswer { task, ticket, run, answers };
                let effects = self.dispatch(answer, Origin::Remote(grants), window, cx);
                match effects.iter().any(|effect| matches!(effect, Effect::AgentAnswers { .. })) {
                    true => ok(json!({ "answered": true })),
                    false => refused(Refused::Stale),
                }
            }
            Ask::Input { .. } if !grants.control => {
                Reply::Json(403, json!({ "error": "typing is off: set remote.control in the settings" }))
            }
            Ask::Input { text, .. } if text.is_empty() => Reply::Json(400, json!({ "error": "no text" })),
            Ask::Input { pane, text } => {
                if let Err(why) = model.remote_input_check(pane) {
                    return refused(why);
                }
                let effects = self.dispatch(Action::RemoteInput { pane, text }, Origin::Remote(grants), window, cx);
                match effects.iter().any(|effect| matches!(effect, Effect::RemoteInput { .. })) {
                    true => ok(json!({ "typed": true })),
                    false => refused(Refused::NotFound),
                }
            }
            Ask::Message { task, text } => {
                if let Err(why) = model.remote_message_check(task, &text, grants) {
                    return refused(why);
                }
                self.dispatch(Action::RemoteMessage { task, text }, Origin::Remote(grants), window, cx);
                ok(json!({ "sent": true }))
            }
            Ask::Stop(task) => {
                if let Err(why) = model.remote_stop_check(task) {
                    return refused(why);
                }
                self.dispatch(Action::RemoteStop { task }, Origin::Remote(grants), window, cx);
                ok(json!({ "stopped": true }))
            }
            Ask::QueueSend(task) => {
                if let Err(why) = model.remote_send_now_check(task, grants) {
                    return refused(why);
                }
                self.dispatch(Action::RemoteSendNow { task }, Origin::Remote(grants), window, cx);
                ok(json!({ "sent": true }))
            }
            Ask::Snooze { task, minutes } => {
                if let Err(why) = model.remote_snooze_check(task) {
                    return refused(why);
                }
                let until = crate::now_ms() + u64::from(minutes) * 60_000;
                self.dispatch(Action::RemoteSnooze { task, until }, Origin::Remote(grants), window, cx);
                ok(json!({ "snoozed": true, "until": until }))
            }
            // Answered as the reader's call comes back (`remote_file`).
            Ask::NewTask { .. } => said(500, "a new task is filed by `remote_file`"),
            Ask::TaskChanges(_) | Ask::TaskChangesFile { .. } => said(500, "changes are read by `remote_changes`"),
            Ask::Say { .. } => said(500, "words are routed by `remote_say`"),
            Ask::Observe => Reply::Digest(self.remote_digest()),
            Ask::Brief(task) => {
                model.remote_brief(task, crate::now_ms()).map_or(refused(Refused::NotFound), |b| ok(json!(b)))
            }
        }
    }

    /// Task `task`'s workspace (`Model::remote_workspace`) with each tab's title as its header
    /// shows it, and each terminal's screen.
    fn remote_workspace(&self, task: u32) -> Option<Value> {
        let view = self.model.remote_workspace(task)?;
        let mut json = json!(view);
        for tab in
            json["panes"].as_array_mut().into_iter().flatten().flat_map(|pane| pane["tabs"].as_array_mut()).flatten()
        {
            let id = tab["id"].as_u64().and_then(|id| u32::try_from(id).ok());
            let Some(pane) = id.and_then(|id| self.model.pane(id)) else { continue };
            tab["title"] = match tab["url"].as_str() {
                // A web tab's is its address's host, from the address already cut (`bare_url`).
                Some(url) => host(url).into(),
                None => self.pane_label(pane).to_string().into(),
            };
            // Never one the device may not watch (`Ask::Terminal`): a machine's, a sign-in.
            let watched = id.filter(|id| self.model.remote_input_check(*id).is_ok());
            if let Some(terminal) = watched.and_then(|id| self.terminals.get(&id)) {
                tab["screen"] = terminal.remote_screen();
            }
        }
        Some(json)
    }

    /// The model's topics and each watched terminal's: its output and size.
    fn remote_digest(&self) -> Vec<(String, u64)> {
        let mut digest = self.model.remote_digest();
        digest.extend(self.remote_changes_digest());
        for pane in self.model.remote_terminals() {
            let Some(terminal) = self.terminals.get(&pane) else { continue };
            let mut hasher = DefaultHasher::new();
            (terminal.output_seq(), terminal.grid_size()).hash(&mut hasher);
            digest.push((format!("terminal/{pane}"), hasher.finish()));
        }
        // A task's city: its checkout's mark and the plan read of it (a new read, a new `Arc`).
        for task in self.model.remote_tasks().into_iter().map(|row| row.id) {
            let Some((dir, mark)) = self.model.remote_city_mark(task) else { continue };
            let plan = self.city.plan(dir).map_or(0, |plan| std::sync::Arc::as_ptr(plan) as usize);
            let mut hasher = DefaultHasher::new();
            (mark, plan).hash(&mut hasher);
            digest.push((format!("city/{task}"), hasher.finish()));
        }
        digest
    }
}

/// `https://me:pw@host:8080/a?x#y`'s `host`: no sign-in, port, path, query or fragment.
pub(crate) fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    match host.strip_prefix('[') {
        // `[::1]:8080`: the brackets' address.
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_web_tabs_title_is_its_host() {
        assert_eq!(host("https://me:pw@host/a?x#y"), "host");
        assert_eq!(host("https://example.com:8443/a"), "example.com");
        assert_eq!(host("http://[::1]:80/"), "::1");
        assert_eq!(host("https://h?q@x"), "h");
    }

    #[test]
    fn a_listener_that_is_off_has_the_token_it_would_have_to_hide() {
        let home = Scratch::dir(&format!("ottospace-remote-hide-{}", std::process::id()));
        let off = Listener::default();
        assert_eq!(off.secret(Some(&home)), "", "none made yet");
        assert!(!token_path(&home).exists(), "nor made by a look");
        let token = token(&home).unwrap();
        assert_eq!(off.secret(Some(&home)), token);
        // A pipe in its place, which nobody writes: no wait.
        fs::remove_file(token_path(&home)).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(token_path(&home)).status().unwrap().success());
        assert_eq!(off.secret(Some(&home)), "");
    }

    #[test]
    fn a_reply_hides_every_live_pass_and_the_token() {
        let dir = crate::pass::minted_dir("remote-sealed");
        let live = crate::pass::Live::mint_in(dir.as_ref()).unwrap();
        let (pass, token) = (live.pass().hex(), "ab".repeat(32));
        let conversation = json!({ "task": 1, "entries": [
            { "kind": "assistant", "text": format!("Your pass is {pass}."), "streaming": false },
            { "kind": "user", "text": format!("open http://h:7878/v1/{token}/tasks") },
        ], "draft": pass });
        let Reply::Json(status, body) = sealed(Reply::Json(200, conversation), &token) else { panic!() };
        let text = body.to_string();
        assert!(status == 200 && !text.contains(&pass) && !text.contains(&token), "{text}");
        assert_eq!(body["entries"][0]["text"], format!("Your pass is {}.", crate::pass::HIDDEN));
        assert_eq!(body["draft"], crate::pass::HIDDEN);
        // Nothing to hide: as it was.
        let plain = json!({ "tasks": [] });
        assert_eq!(sealed(Reply::Json(200, plain.clone()), &token), Reply::Json(200, plain));
    }

    #[test]
    fn a_pass_the_cut_crosses_is_hidden_whole_before_it() {
        use ottospace_core::model::remote::{MAX_CALL_OUTPUT, ToolCall};
        let dir = crate::pass::minted_dir("remote-cut");
        let live = crate::pass::Live::mint_in(dir.as_ref()).unwrap();
        let (pass, token) = (live.pass().hex(), "ab".repeat(32));
        let call = |secret: &str| ToolCall {
            tool: "Bash".into(),
            label: "cat".into(),
            state: ottospace_core::transcript::Call::Done,
            sub: false,
            // The secret starts 10 characters before the cut.
            output: Some(format!("{}{secret} and more", "x".repeat(MAX_CALL_OUTPUT - 10))),
            output_cut: false,
        };
        let calls = ToolCalls { task: 1, group: 1, title: None, calls: vec![call(&pass), call(&token)] };
        for call in cut_calls(calls, &token).calls {
            let output = call.output.unwrap();
            assert!(call.output_cut && !output.contains(&pass[..8]) && !output.contains(&token[..8]), "{output}");
            assert!(output.ends_with(crate::pass::HIDDEN) || output.chars().count() == MAX_CALL_OUTPUT, "{output}");
        }
    }

    #[test]
    fn the_app_and_the_command_make_one_token_between_them() {
        for round in 0..20 {
            let home = Scratch::dir(&format!("ottospace-remote-race-{round}-{}", std::process::id()));
            let made: Vec<String> = std::thread::scope(|scope| {
                let racers: Vec<_> = (0..4).map(|_| scope.spawn(|| token(&home).unwrap())).collect();
                racers.into_iter().map(|racer| racer.join().unwrap()).collect()
            });
            assert!(made.iter().all(|t| *t == made[0]), "round {round}: {made:?}");
            assert_eq!(token(&home).unwrap(), made[0], "the one linked in stays");
        }
    }

    #[test]
    fn the_token_is_made_once_and_the_owners_alone() {
        let home = Scratch::dir(&format!("ottospace-remote-token-{}", std::process::id()));
        let made = token(&home).unwrap();
        assert_eq!(made.len(), 64);
        assert_eq!(token(&home).unwrap(), made, "read again, not made anew");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&token_path(&home)), 0o600);
        assert_eq!(mode(&home.join("remote")), 0o700);
        // A file left readable is made the owner's again.
        fs::set_permissions(token_path(&home), fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(token(&home).unwrap(), made);
        assert_eq!(mode(&token_path(&home)), 0o600);
        // A broken one is replaced.
        fs::write(token_path(&home), "short").unwrap();
        let again = token(&home).unwrap();
        assert!(again != made && again.len() == 64);
    }

    #[test]
    fn loopback_always_and_only_the_named_interfaces() {
        let none = settings::Remote::default();
        assert_eq!(addresses(&none), vec![SocketAddr::from(([127, 0, 0, 1], settings::Remote::DEFAULT_PORT))]);
        let lo = settings::Remote { port: Some(9), interfaces: vec!["lo0".into(), "nope0".into()], control: None };
        assert_eq!(addresses(&lo), vec![SocketAddr::from(([127, 0, 0, 1], 9))], "loopback once");
    }
}
