//! Shell half of remote devices' dev transport (`remote` flag; `ottospace_core::model::remote`):
//! the token, the addresses to listen on, the listener kept to the settings, and each device's
//! request answered from the model and the terminals. The core decides; this serves.

use std::fs::{self, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::features::Feature;
use ottospace_core::model::remote::{Grants, Refused};
use ottospace_core::{Action, Effect, Origin, compose, settings};
use ottospace_remote::server::{Ask, Call, Config, Reply, Server};
use serde_json::{Value, json};

use crate::collect::random_hex;
use crate::{Workspace, config, event_log, tags};

mod voice;

/// How often the interfaces' addresses are read again: a new Wi-Fi address moves the listener.
const ADDRESSES_EVERY: Duration = Duration::from_secs(5);

/// The listener while the flag is on, kept to the settings.
#[derive(Default)]
pub(crate) struct Listener {
    running: Option<Running>,
    /// What last failed to start (a port in use): not tried again until the settings change.
    failed: Option<Wanted>,
    /// The addresses wanted, and when they were read.
    read: Option<(Instant, Vec<SocketAddr>)>,
    /// New tasks waiting on the tags reader (`Ask::NewTask`): its call number, and the device's call.
    filing: Vec<(u64, Call)>,
}

struct Running {
    server: Server,
    calls: Receiver<Call>,
    wanted: Wanted,
}

/// What the settings ask for, the addresses read.
#[derive(Clone, PartialEq)]
struct Wanted {
    addrs: Vec<SocketAddr>,
    control: bool,
}

/// The token's file: `<home>/remote/token`, the owner's alone.
fn token_path(home: &Path) -> PathBuf {
    home.join("remote").join("token")
}

/// The token, made once: 32 random bytes as hex. The folder is 0700, the file 0600. The app and
/// `ottospace remote` may both make it at once: the first file linked in place wins, the other reads it.
pub(crate) fn token(home: &Path) -> io::Result<String> {
    let path = token_path(home);
    let read = || {
        let token = fs::read_to_string(&path).ok()?;
        let token = token.trim();
        (token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())).then(|| token.to_string())
    };
    if let Some(token) = read() {
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        return Ok(token);
    }
    let dir = path.parent().unwrap_or(home);
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    // A file there is broken (read failed): it goes.
    if path.exists() {
        fs::remove_file(&path)?;
    }
    // Written whole beside it, then linked in: never a half-written token to read.
    let token = random_hex(32)?;
    let draft = dir.join(format!(".token.{}.tmp", std::process::id()));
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
    let port = remote.port();
    let mut addrs = vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)];
    for (name, ip) in interface_ips() {
        if remote.interfaces.contains(&name) && !ip.is_loopback() {
            addrs.push(SocketAddr::new(IpAddr::V4(ip), port));
        }
    }
    addrs.dedup();
    addrs
}

/// Every up interface's IPv4 addresses, by name (`getifaddrs`).
fn interface_ips() -> Vec<(String, Ipv4Addr)> {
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
    for url in urls(&addresses(&remote), &token) {
        println!("{url}");
    }
    0
}

impl Listener {
    /// Starts, moves or stops the listener to match `wanted` (`None`: the flag is off).
    fn keep_to(&mut self, wanted: Option<&settings::Remote>) {
        let Some(remote) = wanted else {
            (self.running, self.failed, self.read) = (None, None, None);
            self.filing.clear();
            return;
        };
        let stale = self.read.as_ref().is_none_or(|(at, _)| at.elapsed() >= ADDRESSES_EVERY);
        if stale {
            self.read = Some((Instant::now(), addresses(remote)));
        }
        let addrs = self.read.as_ref().map(|(_, addrs)| addrs.clone()).unwrap_or_default();
        let wanted = Wanted { addrs, control: remote.control.unwrap_or(false) };
        if self.running.as_ref().is_some_and(|running| running.wanted == wanted)
            || self.failed.as_ref() == Some(&wanted)
        {
            return;
        }
        // Stopped first: its port is free for the new one.
        self.running = None;
        let Some(home) = config::get().home.as_deref() else { return };
        match self.start(home, wanted.clone()) {
            Ok(running) => {
                let (addresses, port) = (running.server.addrs().len(), remote.port());
                event_log::event(
                    "remote_listening",
                    json!({ "addresses": addresses, "port": port, "control": wanted.control }),
                );
                (self.running, self.failed) = (Some(running), None);
            }
            Err(err) => {
                eprintln!("remote: not listening: {err}");
                event_log::event("remote_failed", json!({ "error": format!("{:?}", err.kind()) }));
                self.failed = Some(wanted);
            }
        }
    }

    fn start(&self, home: &Path, wanted: Wanted) -> io::Result<Running> {
        let config = Config {
            addrs: wanted.addrs.clone(),
            token: token(home)?,
            epoch: random_hex(8)?,
            transcribe: voice::transcriber(),
        };
        let (calls, received) = channel();
        // The ticker's look for changes is routine: it must not keep the loop at full rate.
        let wake = |routine| if routine { ottospace_mac::wake::nudge() } else { ottospace_mac::wake::post() };
        let server = Server::start(config, calls, wake)?;
        Ok(Running { server, calls: received, wanted })
    }

    fn grants(&self) -> Grants {
        let control = self.running.as_ref().is_some_and(|running| running.wanted.control);
        Grants { read: true, answer: true, start: true, control }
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
        Refused::Stopping => said(409, "its agent is stopping: ask again once it has"),
        Refused::Full => said(409, "its queue is full"),
        Refused::Done => said(409, "the task is done: open it on the Mac to go on"),
    }
}

impl Workspace {
    /// Each frame: the listener kept to the flag and settings, and the devices' requests answered.
    pub(crate) fn serve_remote(&mut self, window: &Window, cx: &mut Context<Self>) {
        let settings = config::live();
        let wanted = settings.remote.clone().unwrap_or_default();
        self.remote.keep_to(self.on(Feature::Remote).then_some(&wanted));
        let calls: Vec<Call> = self.remote.running.iter().flat_map(|running| running.calls.try_iter()).collect();
        // One the device gave up on is not carried out late (`Call::expired`).
        for call in calls.into_iter().filter(|call| !call.expired()) {
            match call.ask {
                Ask::NewTask { .. } => self.remote_file(call),
                ask => drop(call.reply.send(self.remote_reply(ask, window, cx))),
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
            _ if !self.remote.grants().start => Some(said(403, "starting tasks is off")),
            _ if text.trim().is_empty() => Some(said(400, "no text")),
            (Some(name), _) if !repos.iter().any(|n| n.eq_ignore_ascii_case(name)) => {
                Some(said(422, "no repository of that name: `GET tasks` lists them under `repos`"))
            }
            (_, None) => Some(said(503, "tags cannot be read: the reader did not start")),
            _ => None,
        };
        if let Some(refusal) = refusal {
            return drop(call.reply.send(refusal));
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
        let _ = reply.send(match self.model.tasks.list.get(before) {
            Some(task) => ok(json!({ "task": task.id })),
            None => said(422, "the text has no title"),
        });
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
            Ask::Conversation(task) => {
                model.remote_conversation(task).map_or(refused(Refused::NotFound), |c| ok(json!(c)))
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
            Ask::Answer { task, ticket, answers } => {
                if let Err(why) = model.remote_answer_check(task, ticket, &answers) {
                    return refused(why);
                }
                // Checked again as it is carried out (a tick may come first): what it did is the reply.
                let effects =
                    self.dispatch(Action::RemoteAnswer { task, ticket, answers }, Origin::Remote(grants), window, cx);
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
                if let Err(why) = model.remote_message_check(task, &text) {
                    return refused(why);
                }
                self.dispatch(Action::RemoteMessage { task, text }, Origin::Remote(grants), window, cx);
                ok(json!({ "sent": true }))
            }
            // Answered as the reader's call comes back (`remote_file`).
            Ask::NewTask { .. } => said(500, "a new task is filed by `remote_file`"),
            Ask::Observe => Reply::Digest(self.remote_digest()),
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
            tab["title"] = self.pane_label(pane).to_string().into();
            if let Some(terminal) = id.and_then(|id| self.terminals.get(&id)) {
                tab["screen"] = terminal.remote_screen();
            }
        }
        Some(json)
    }

    /// The model's topics and each watched terminal's: its output and size.
    fn remote_digest(&self) -> Vec<(String, u64)> {
        let mut digest = self.model.remote_digest();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn the_token_is_made_once_and_the_owners_alone() {
        let home = Scratch::dir("ottospace-remote-token");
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
