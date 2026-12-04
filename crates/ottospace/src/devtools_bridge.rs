//! A web pane's DevTools (`Kind::WebTools`): CEF draws no DevTools offscreen, so Chromium's own
//! DevTools page is opened as a page, and speaks to the page it inspects over a WebSocket on
//! 127.0.0.1 at a secret path, one per link. Each message goes on to the page's own DevTools
//! (`send_dev_tools_message`, in `web.rs`) and its answers come back.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tungstenite::{Error, Message};

/// How often a connection looks for answers to send while it waits for the page's DevTools.
const POLL: Duration = Duration::from_millis(15);
/// How long a connection may take to say its path: a silent one holds no thread for long.
const HANDSHAKE: Duration = Duration::from_secs(5);

/// One DevTools page's tie to one inspected page: a new one when either opens again.
pub(crate) type Link = u64;

#[derive(Default)]
struct Shared {
    /// Each link's secret path, while the link lives: DevTools reloaded connect again.
    secrets: HashMap<String, Link>,
    /// What goes to each link's DevTools, by its connection's number. Removed: that connection ends.
    outbound: HashMap<Link, (u64, Sender<String>)>,
}

pub(crate) struct Bridge {
    port: u16,
    shared: Arc<Mutex<Shared>>,
    inbound: Receiver<(Link, u64, String)>,
}

/// The next link, and the next connection.
static NEXT: AtomicU64 = AtomicU64::new(1);

impl Bridge {
    /// Listens on 127.0.0.1, a port the system picks. `wake`: a message came in.
    pub(crate) fn start(wake: fn()) -> Option<Bridge> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
        let port = listener.local_addr().ok()?.port();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (to_main, inbound) = channel();
        let serving = shared.clone();
        std::thread::Builder::new()
            .name("devtools-bridge".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (shared, to_main) = (serving.clone(), to_main.clone());
                    let _ = std::thread::Builder::new()
                        .name("devtools-connection".into())
                        .spawn(move || connection(stream, &shared, &to_main, wake));
                }
            })
            .ok()?;
        Some(Bridge { port, shared, inbound })
    }

    /// A new link, and where its DevTools connect: `127.0.0.1:<port>/<secret>`.
    pub(crate) fn link(&self) -> Option<(Link, String)> {
        let secret = crate::collect::new_word()?;
        let link = NEXT.fetch_add(1, Ordering::Relaxed);
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).secrets.insert(secret.clone(), link);
        Some((link, format!("127.0.0.1:{}/{secret}", self.port)))
    }

    /// Link `link` ended: its secret and its connection too.
    pub(crate) fn forget(&self, link: Link) {
        let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        shared.secrets.retain(|_, of| *of != link);
        shared.outbound.remove(&link);
    }

    /// The messages DevTools sent since the last look, by link and connection.
    pub(crate) fn take(&self) -> Vec<(Link, u64, String)> {
        self.inbound.try_iter().collect()
    }

    /// `text` to link `link`'s DevTools, if connected; `to`: only while that connection is (an
    /// answer, never to the DevTools reloaded since: they may use its id again).
    pub(crate) fn send(&self, link: Link, to: Option<u64>, text: String) {
        if let Some((number, out)) = self.shared.lock().unwrap_or_else(PoisonError::into_inner).outbound.get(&link)
            && to.is_none_or(|to| to == *number)
        {
            let _ = out.send(text);
        }
    }
}

/// One DevTools page's connection: refused unless its path is a live link's secret. A second
/// connection of a link (DevTools reloaded) replaces the first.
fn connection(stream: TcpStream, shared: &Mutex<Shared>, to_main: &Sender<(Link, u64, String)>, wake: fn()) {
    if stream.set_read_timeout(Some(HANDSHAKE)).is_err() {
        return;
    }
    let found = std::cell::Cell::new(None);
    let accepted = tungstenite::accept_hdr(stream, |request: &tungstenite::handshake::server::Request, response| {
        let secret = request.uri().path().trim_start_matches('/');
        found.set(shared.lock().unwrap_or_else(PoisonError::into_inner).secrets.get(secret).copied());
        match found.get() {
            Some(_) => Ok(response),
            None => {
                let mut refused = tungstenite::handshake::server::ErrorResponse::new(None);
                *refused.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
                Err(refused)
            }
        }
    });
    let (Ok(mut socket), Some(link)) = (accepted, found.get()) else { return };
    if socket.get_ref().set_read_timeout(Some(POLL)).is_err() {
        return;
    }
    let (out, outbound) = channel();
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    {
        let mut shared = shared.lock().unwrap_or_else(PoisonError::into_inner);
        // Its link forgotten during the handshake: nothing to connect to.
        if !shared.secrets.values().any(|of| *of == link) {
            return;
        }
        shared.outbound.insert(link, (number, out));
    }
    loop {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let _ = to_main.send((link, number, text.to_string()));
                wake();
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
        loop {
            match outbound.try_recv() {
                Ok(text) => {
                    if socket.send(Message::text(text)).is_err() {
                        return;
                    }
                }
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => break,
            }
        }
    }
    // Closed from its side: its answers have nowhere to go, unless a newer connection took over.
    let mut shared = shared.lock().unwrap_or_else(PoisonError::into_inner);
    if shared.outbound.get(&link).is_some_and(|(of, _)| *of == number) {
        shared.outbound.remove(&link);
    }
}

/// Where the top-level `"id"` of a DevTools message is, and its value: found without parsing
/// the rest, which may nest deeper than a parser allows (a whole DOM's tree).
pub(crate) fn top_id(text: &str) -> Option<(std::ops::Range<usize>, i64)> {
    let bytes = text.as_bytes();
    let (mut depth, mut i, mut key) = (0usize, 0usize, true);
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let start = i + 1;
                i = start;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                // An unclosed string: no message.
                if i >= bytes.len() {
                    return None;
                }
                // `"id":` at the top: its number follows.
                if depth == 1 && key && text.get(start..i) == Some("id") {
                    let value = text.get(i + 1..)?.trim_start().strip_prefix(':')?.trim_start();
                    let from = text.len() - value.len();
                    let len = value.find(|c: char| !(c.is_ascii_digit() || c == '-')).unwrap_or(value.len());
                    return Some((from..from + len, value.get(..len)?.parse().ok()?));
                }
            }
            b'{' => (depth, key) = (depth + 1, true),
            b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            // In the top object: a key after each comma, a value after each colon.
            b',' if depth == 1 => key = true,
            b':' => key = false,
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::top_id;

    #[test]
    fn the_top_level_id_is_found_however_deep_the_rest() {
        let find = |text: &str| top_id(text).map(|(at, id)| (text[at].to_string(), id));
        assert_eq!(find(r#"{"id":7,"result":{}}"#), Some(("7".to_string(), 7)));
        assert_eq!(find(r#"{"result":{"id":3,"x":"\"id\":9"}, "id" : 12}"#), Some(("12".to_string(), 12)));
        assert_eq!(find(r#"{"method":"DOM.childNodeInserted","params":{"id":1}}"#), None);
        assert_eq!(find(r#"{"x":["id",{"id":2}],"id":-1}"#), Some(("-1".to_string(), -1)));
        // Cut short or odd: none, never a panic.
        for odd in [r#"{"id"#, r#"{"id\"#, r#"{"id":"#, r#"{"id": x}"#, r#"{"id""#] {
            assert_eq!(top_id(odd), None, "{odd}");
        }
        assert_eq!(find(r#"{"é":1,"id":3}"#), Some(("3".to_string(), 3)));
        let deep = format!(r#"{{"id":5,"result":{}{}}}"#, "[".repeat(5000), "]".repeat(5000));
        assert_eq!(find(&deep), Some(("5".to_string(), 5)));
    }
}
