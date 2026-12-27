//! A machine's desktop in a pane (`Page::Desktop`): the page the machine serves on its own loopback (noVNC,
//! say), by its provider's `desktop`. An SSH forward takes it to a socket file only this user opens, and a
//! gate on 127.0.0.1 passes on what comes by the desktop's secret path alone: such a desktop often has no
//! password, and any site open in a browser may try this Mac's ports.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ottospace_core::hosts::HostId;
use ottospace_core::settings::{Desktop as At, Provider};

/// How long a caller has to say what it asks for, and a machine to answer.
const ASKS: Duration = Duration::from_secs(5);
const ANSWERS: Duration = Duration::from_secs(30);
/// The longest request head passed on.
const HEAD: usize = 32 * 1024;
/// Said over SSH once the forward is up.
const HERE: &str = "echo desktop:up; exec cat >/dev/null";

/// Each open desktop's socket file, by its secret.
type Doors = Arc<Mutex<HashMap<String, PathBuf>>>;

/// The listener, from the first desktop opened to the app's end.
struct Gate {
    port: u16,
    doors: Doors,
}

impl Gate {
    fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let (port, doors) = (listener.local_addr()?.port(), Doors::default());
        let serving = doors.clone();
        std::thread::Builder::new().name("desktop-gate".into()).spawn(move || {
            for stream in listener.incoming().flatten() {
                let doors = serving.clone();
                let _ = std::thread::Builder::new()
                    .name("desktop-connection".into())
                    .spawn(move || drop(pass(stream, &doors)));
            }
        })?;
        Ok(Self { port, doors })
    }
}

/// A request's head from `from`, to its blank line, and what came after it.
fn head(from: &mut impl Read) -> std::io::Result<(String, Vec<u8>)> {
    let (mut said, mut some) = (Vec::new(), [0; 4096]);
    loop {
        if let Some(end) = said.windows(4).position(|w| w == b"\r\n\r\n") {
            let after = said.split_off(end + 4);
            let head = String::from_utf8(said).map_err(|_| ErrorKind::InvalidData)?;
            return Ok((head, after));
        }
        match from.read(&mut some)? {
            0 => return Err(ErrorKind::UnexpectedEof.into()),
            n if said.len() + n > HEAD => return Err(ErrorKind::InvalidData.into()),
            n => said.extend_from_slice(&some[..n]),
        }
    }
}

/// The secret `head` asks by, and the head as the machine is given it: the path without the secret, one
/// request a connection (a second would pass unread), but for a WebSocket. `None`: not one to pass on.
fn passed(head: &str) -> Option<(&str, String, bool)> {
    let (first, rest) = head.split_once("\r\n")?;
    let path = first.strip_prefix("GET /")?.strip_suffix(" HTTP/1.1")?;
    let (secret, mut path) = path.split_once('/')?;
    // A page that puts its WebSocket's path after its own says the secret twice.
    while let Some(after) = path.strip_prefix(secret).and_then(|p| p.strip_prefix('/')) {
        path = after;
    }
    let is = |line: &str, name: &str| line.split(':').next().is_some_and(|n| n.trim().eq_ignore_ascii_case(name));
    let socket = rest.lines().any(|line| {
        is(line, "upgrade") && line.split_once(':').is_some_and(|(_, v)| v.trim().eq_ignore_ascii_case("websocket"))
    });
    let mut given = format!("GET /{path} HTTP/1.1\r\n");
    let dropped = ["connection", "keep-alive", "content-length", "transfer-encoding"];
    for line in rest.lines().filter(|l| !l.is_empty() && (socket || !dropped.iter().any(|name| is(l, name)))) {
        given.push_str(line);
        given.push_str("\r\n");
    }
    given.push_str(if socket { "\r\n" } else { "Connection: close\r\n\r\n" });
    Some((secret, given, socket))
}

fn refuse(mut to: TcpStream, status: &str, why: &str) -> std::io::Result<()> {
    let len = why.len();
    write!(
        to,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{why}"
    )
}

/// One connection, to the desktop its path's secret opens.
fn pass(mut caller: TcpStream, doors: &Mutex<HashMap<String, PathBuf>>) -> std::io::Result<()> {
    caller.set_read_timeout(Some(ASKS))?;
    // Each key and pointer move at once.
    caller.set_nodelay(true)?;
    let (head, after) = head(&mut caller)?;
    let door = |secret: &str| doors.lock().unwrap_or_else(PoisonError::into_inner).get(secret).cloned();
    let Some((door, given, socket)) = passed(&head).and_then(|(s, given, socket)| Some((door(s)?, given, socket)))
    else {
        return refuse(caller, "403 Forbidden", "");
    };
    let Ok(mut machine) = UnixStream::connect(door) else {
        return refuse(caller, "502 Bad Gateway", "The machine is not connected: ottospace connects it again.");
    };
    machine.write_all(given.as_bytes())?;
    if !socket {
        machine.set_read_timeout(Some(ANSWERS))?;
        std::io::copy(&mut machine, &mut caller)?;
        return caller.shutdown(Shutdown::Both);
    }
    machine.write_all(&after)?;
    caller.set_read_timeout(None)?;
    let (mut from, mut to) = (caller.try_clone()?, machine.try_clone()?);
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut from, &mut to);
        let _ = to.shutdown(Shutdown::Both);
    });
    let _ = std::io::copy(&mut machine, &mut caller);
    caller.shutdown(Shutdown::Both)
}

/// How a desktop's pane is drawn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Shown {
    /// Its SSH session starts, or starts again: why the last ended.
    Opening(Option<String>),
    /// The page at this address, its secret in it.
    Up(String),
}

/// One machine's, kept up until dropped.
struct Desk {
    host: HostId,
    provider: Provider,
    at: At,
    secret: String,
    doors: Doors,
    stop: Arc<AtomicBool>,
    shown: Arc<Mutex<Shown>>,
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.doors.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.secret);
    }
}

impl Desk {
    fn start(gate: &Gate, host: HostId, provider: Provider, at: At) -> Option<Self> {
        let secret = crate::collect::new_word()?;
        // Its own folder, this user's alone. Short: a socket's path has 104 bytes.
        let dir = std::env::temp_dir().join(format!("otto-desk-{}", crate::collect::new_word()?));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
        let door = dir.join("s");
        gate.doors.lock().unwrap_or_else(PoisonError::into_inner).insert(secret.clone(), door.clone());
        let url =
            format!("http://127.0.0.1:{}/{secret}{}", gate.port, at.path.replace("{base}", &format!("{secret}/")));
        let (stop, shown) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Shown::Opening(None))));
        let (id, by, to, stopped, says) = (host.clone(), provider.clone(), at.clone(), stop.clone(), shown.clone());
        std::thread::spawn(move || {
            super::hosts::again(&stopped.clone(), || {
                let why = carry(&by, &id, &to, &door, &url, &stopped, &says);
                say(&says, Shown::Opening(Some(why)));
            });
            let _ = std::fs::remove_dir_all(&dir);
        });
        Some(Self { host, provider, at, secret, doors: gate.doors.clone(), stop, shown })
    }
}

/// `shown` from now on; once up, its page is left to connect again by itself.
fn say(shown: &Mutex<Shown>, now: Shown) {
    let mut shown = shown.lock().unwrap_or_else(PoisonError::into_inner);
    if !matches!(*shown, Shown::Up(_)) {
        *shown = now;
    }
    ottospace_mac::wake::post();
}

/// One SSH session, its forward from `door` to the machine's page. Returns why it ended.
fn carry(
    provider: &Provider,
    host: &HostId,
    at: &At,
    door: &Path,
    url: &str,
    stop: &Arc<AtomicBool>,
    shown: &Arc<Mutex<Shown>>,
) -> String {
    // The last session's: SSH takes no path that is there.
    let _ = std::fs::remove_file(door);
    let forward = format!("{}:127.0.0.1:{}", door.display(), at.port);
    let (door, path, port, url) = (door.to_path_buf(), at.path.clone(), at.port, url.to_string());
    let (stopped, says) = (stop.clone(), shown.clone());
    super::hosts::hold(provider, host, &["-L", &forward], HERE, None, stop, move |line| {
        if line != "desktop:up" {
            return;
        }
        // It may start after the machine: asked for a while.
        for _ in 0..30 {
            if stopped.load(Ordering::Relaxed) {
                return;
            }
            if answers(&door, &path) {
                return say(&says, Shown::Up(url.clone()));
            }
            say(&says, Shown::Opening(Some(format!("nothing answers on its port {port}"))));
            std::thread::sleep(Duration::from_secs(2));
        }
    })
}

/// Whether the machine's page is served, whatever it says.
fn answers(door: &Path, path: &str) -> bool {
    let ask = || {
        let mut machine = UnixStream::connect(door)?;
        machine.set_read_timeout(Some(ANSWERS))?;
        let path = path.split('?').next().unwrap_or("/");
        write!(machine, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")?;
        let mut first = [0; 5];
        machine.read_exact(&mut first)?;
        Ok::<_, std::io::Error>(first == *b"HTTP/")
    };
    ask().unwrap_or(false)
}

/// The desktops open.
#[derive(Default)]
pub(crate) struct Desks {
    gate: Option<Gate>,
    desks: Vec<Desk>,
}

impl Desks {
    /// One for each of `wanted`, started only while `may` says so; the rest end.
    pub(crate) fn keep(&mut self, wanted: Vec<(HostId, Provider)>, may: impl Fn(&HostId) -> bool) {
        let same = |d: &Desk, (host, provider): &(HostId, Provider)| {
            let of = |p: &Provider| (p.check.clone(), p.ssh.clone());
            d.host == *host && of(&d.provider) == of(provider) && provider.desktop.as_ref() == Some(&d.at)
        };
        self.desks.retain(|d| wanted.iter().any(|w| same(d, w)));
        for (host, provider) in wanted {
            if self.desks.iter().any(|d| d.host == host) || !may(&host) {
                continue;
            }
            let Some(at) = provider.desktop.clone() else { continue };
            if self.gate.is_none() {
                self.gate = Gate::start().ok();
            }
            self.desks.extend(self.gate.as_ref().and_then(|gate| Desk::start(gate, host, provider, at)));
        }
    }

    /// `host`'s; `None`: not started, its machine not connected.
    pub(crate) fn shown(&self, host: &HostId) -> Option<Shown> {
        let desk = self.desks.iter().find(|d| d.host == *host)?;
        Some(desk.shown.lock().unwrap_or_else(PoisonError::into_inner).clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    /// Against a machine of the user's, by hand: `OTTOSPACE_TEST_DESKTOP` is a provider's settings (its
    /// `ssh` and `desktop`), `OTTOSPACE_TEST_MACHINE` its id. Prints where the page is, for two minutes.
    #[test]
    #[ignore = "needs a machine"]
    fn a_real_machines_desktop_opens() {
        let provider: Provider = serde_json::from_str(&std::env::var("OTTOSPACE_TEST_DESKTOP").unwrap()).unwrap();
        let host = HostId { provider: "lab".into(), id: std::env::var("OTTOSPACE_TEST_MACHINE").unwrap() };
        let mut desks = Desks::default();
        desks.keep(vec![(host.clone(), provider)], |_| true);
        let began = std::time::Instant::now();
        while began.elapsed() < Duration::from_secs(120) {
            println!("{:?} {:?}", began.elapsed(), desks.shown(&host));
            std::thread::sleep(Duration::from_secs(3));
        }
    }

    #[test]
    fn a_request_is_passed_on_without_its_secret_and_alone() {
        let plain = "GET /s3/vnc.html?a=1 HTTP/1.1\r\nHost: x\r\nConnection: keep-alive\r\nContent-Length: 9\r\n\r\n";
        let given = "GET /vnc.html?a=1 HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
        assert_eq!(passed(plain), Some(("s3", given.to_string(), false)));
        let socket = "GET /s3/s3/websockify HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n";
        let given = "GET /websockify HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n";
        assert_eq!(passed(socket), Some(("s3", given.to_string(), true)));
        for odd in ["POST /s3/a HTTP/1.1\r\n\r\n", "GET /s3 HTTP/1.1\r\n\r\n", "GET http://x/s3/ HTTP/1.1\r\n\r\n"] {
            assert_eq!(passed(odd), None, "{odd}");
        }
    }

    #[test]
    fn only_the_secret_path_reaches_the_machine() {
        let dir = std::env::temp_dir().join(format!("otto-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let door = dir.join("s");
        let machine = UnixListener::bind(&door).unwrap();
        // It says what it was asked; a WebSocket's bytes come back as they went.
        std::thread::spawn(move || {
            for mut stream in machine.incoming().flatten() {
                let Ok((asked, after)) = head(&mut stream) else { continue };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\n\r\n{asked}");
                let _ = stream.write_all(&after);
                if asked.contains("Upgrade") {
                    let mut back = stream.try_clone().unwrap();
                    let _ = std::io::copy(&mut stream, &mut back);
                }
            }
        });
        let gate = Gate::start().unwrap();
        gate.doors.lock().unwrap().insert("s3".into(), door.clone());
        let ask = |text: &str| {
            let mut to = TcpStream::connect(("127.0.0.1", gate.port)).unwrap();
            to.set_read_timeout(Some(ASKS)).unwrap();
            to.write_all(text.as_bytes()).unwrap();
            to
        };
        let all = |mut from: TcpStream| {
            let mut said = String::new();
            let _ = from.read_to_string(&mut said);
            said
        };
        let page = all(ask("GET /s3/vnc.html HTTP/1.1\r\n\r\nGET /other HTTP/1.1\r\n\r\n"));
        assert!(page.contains("GET /vnc.html HTTP/1.1") && !page.contains("other"), "{page}");
        for refused in ["GET /vnc.html HTTP/1.1\r\n\r\n", "GET /s4/vnc.html HTTP/1.1\r\n\r\n"] {
            assert!(all(ask(refused)).starts_with("HTTP/1.1 403"));
        }
        let mut socket = ask("GET /s3/ws HTTP/1.1\r\nUpgrade: websocket\r\n\r\nfirst ");
        socket.write_all(b"second").unwrap();
        let mut said = Vec::new();
        while !said.ends_with(b"first second") {
            let mut one = [0];
            socket.read_exact(&mut one).unwrap();
            said.push(one[0]);
        }
        let _ = socket.shutdown(Shutdown::Both);
        assert!(answers(&door, "/vnc.html?x"));
        // Its SSH gone: said, never another's page.
        std::fs::remove_file(&door).unwrap();
        assert!(all(ask("GET /s3/vnc.html HTTP/1.1\r\n\r\n")).starts_with("HTTP/1.1 502"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
