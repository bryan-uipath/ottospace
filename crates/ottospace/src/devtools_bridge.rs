//! A web pane's DevTools (`Kind::WebTools`): CEF draws no DevTools offscreen, so Chromium's own
//! DevTools page is opened as a page, and speaks to the page it inspects over a WebSocket on
//! 127.0.0.1 at a secret path, one connection per pane. Each message goes on to the page's own
//! DevTools (`send_dev_tools_message`, in `web.rs`) and its answers come back.

use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ottospace_core::model::PaneId;
use tungstenite::{Error, Message};

/// How often a connection looks for answers to send while it waits for the page's DevTools.
const POLL: Duration = Duration::from_millis(15);

#[derive(Default)]
struct Shared {
    /// Each pane's secret path, until its DevTools connect: once only.
    waiting: HashMap<String, PaneId>,
    /// What goes to each pane's DevTools. Removed: its connection ends.
    outbound: HashMap<PaneId, Sender<String>>,
}

pub(crate) struct Bridge {
    port: u16,
    shared: Arc<Mutex<Shared>>,
    inbound: Receiver<(PaneId, String)>,
}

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

    /// Where pane `pane`'s DevTools connect, once: `127.0.0.1:<port>/<secret>`.
    pub(crate) fn address(&self, pane: PaneId) -> Option<String> {
        let mut bytes = [0u8; 16];
        std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).ok()?;
        let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        self.lock().waiting.insert(secret.clone(), pane);
        Some(format!("127.0.0.1:{}/{secret}", self.port))
    }

    /// Pane `pane`'s DevTools closed: its path, if unused, and its connection end.
    pub(crate) fn forget(&self, pane: PaneId) {
        let mut shared = self.lock();
        shared.waiting.retain(|_, of| *of != pane);
        shared.outbound.remove(&pane);
    }

    /// The messages pane DevTools sent since the last look, by pane.
    pub(crate) fn take(&self) -> Vec<(PaneId, String)> {
        self.inbound.try_iter().collect()
    }

    /// `text` to pane `pane`'s DevTools, if connected.
    pub(crate) fn send(&self, pane: PaneId, text: String) {
        if let Some(out) = self.lock().outbound.get(&pane) {
            let _ = out.send(text);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One DevTools page's connection: refused unless its path is a pane's secret.
fn connection(stream: TcpStream, shared: &Mutex<Shared>, to_main: &Sender<(PaneId, String)>, wake: fn()) {
    let lock = || shared.lock().unwrap_or_else(PoisonError::into_inner);
    let found = std::cell::Cell::new(None);
    let accepted = tungstenite::accept_hdr(stream, |request: &tungstenite::handshake::server::Request, response| {
        let secret = request.uri().path().trim_start_matches('/');
        found.set(lock().waiting.remove(secret));
        match found.get() {
            Some(_) => Ok(response),
            None => {
                let mut refused = tungstenite::handshake::server::ErrorResponse::new(None);
                *refused.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
                Err(refused)
            }
        }
    });
    let (Ok(mut socket), Some(pane)) = (accepted, found.get()) else { return };
    let (out, outbound) = channel();
    lock().outbound.insert(pane, out);
    if socket.get_ref().set_read_timeout(Some(POLL)).is_err() {
        return;
    }
    loop {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let _ = to_main.send((pane, text.to_string()));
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
    // Closed from its side: its answers have nowhere to go.
    lock().outbound.remove(&pane);
}
