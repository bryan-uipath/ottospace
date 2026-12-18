//! Pairing (`plan.md` §3): `XXpsk3`, the code its pre-shared key, the worker the initiator. The
//! main collects the code before it accepts a handshake. The first peer whose message 3 passes is
//! held and spends the code. The main commits to a nonce, the worker sends its own, the main
//! reveals: both users compare six digits of the hash and both nonces. The worker's user allows,
//! then the main's pairs (`Confirm{hash}` each way). A side that has sent and received a confirm
//! writes its pin, pending, and sends `Paired`; the peer's `Paired` makes it active. A rejection,
//! or any failure of the held candidate, burns the code. The pairing connection then closes: work
//! flows over `reconnect`.

use serde::{Deserialize, Serialize};
use snow::HandshakeState;

use crate::code::PairingCode;
use crate::limits::ConnId;
use crate::msg::{PairToMain, PairToWorker, WorkerHello};
use crate::noise::{self, Keypair, PAIR, Session};
use crate::{Error, Key};

/// How long a pairing window is open.
pub const WINDOW_MS: u64 = 120_000;
/// How long a pin may stay pending: when only one side wrote its pin, the other never connects.
pub const PENDING_MS: u64 = 600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinState {
    /// Written, the peer's not yet known to be: authorizes nothing but reconciliation.
    Pending,
    Active,
}

/// The peer's key as kept on disk, with the pairing's handshake hash. `written`: the caller's
/// clock, in milliseconds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub peer: Key,
    pub pairing: Key,
    pub state: PinState,
    pub written: u64,
}

impl Pin {
    /// Pending for longer than `PENDING_MS`: discard it, and say to pair again.
    pub fn lapsed(&self, now: u64) -> bool {
        self.state == PinState::Pending && now.saturating_sub(self.written) >= PENDING_MS
    }
}

/// What the shell shows or does after a step.
#[derive(Debug, PartialEq, Eq)]
pub enum Notice {
    /// On the main: the worker and the digits to compare.
    Worker { digits: String, hello: WorkerHello },
    /// On the worker: the main and the digits to compare.
    Main { digits: String, name: String },
    /// On the main: the worker's user allowed. Pair is enabled.
    Allowed,
    /// Write this pin, pending, then call `committed`.
    Commit(Pin),
    /// Both pins are written: mark it active and erase the code.
    Paired,
}

/// Bytes to write (frames), and what to show.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub send: Vec<u8>,
    pub notice: Option<Notice>,
}

impl Step {
    fn send(send: Vec<u8>) -> Self {
        Self { send, notice: None }
    }
    fn notice(notice: Notice) -> Self {
        Self { send: Vec::new(), notice: Some(notice) }
    }
}

/// After the handshake: the comparison and the two-phase commit.
struct Talk {
    session: Session,
    /// This side's nonce.
    nonce: Key,
    compared: bool,
    sent: bool,
    got: bool,
    committed: bool,
    peer_paired: bool,
}

impl Talk {
    fn new(session: Session, nonce: Key) -> Self {
        Self { session, nonce, compared: false, sent: false, got: false, committed: false, peer_paired: false }
    }

    fn pin(&self, now: u64) -> Pin {
        Pin { peer: self.session.remote(), pairing: self.session.hash(), state: PinState::Pending, written: now }
    }

    /// The peer's `Confirm`: for this handshake, once, after the comparison.
    fn got_confirm(&mut self, hash: Key) -> Result<(), Error> {
        if !self.compared || self.got {
            return Err(Error::Malformed);
        }
        if hash != self.session.hash() {
            return Err(Error::HashMismatch);
        }
        self.got = true;
        Ok(())
    }

    /// The peer's `Paired`: it has sent and received a confirm, so must we have. True: done.
    fn got_paired(&mut self) -> Result<bool, Error> {
        if !(self.sent && self.got) || self.peer_paired {
            return Err(Error::Malformed);
        }
        self.peer_paired = true;
        Ok(self.committed)
    }

    /// Our pin is written. True: done.
    fn commit(&mut self) -> Result<bool, Error> {
        if !(self.sent && self.got) || self.committed {
            return Err(Error::NotYet);
        }
        self.committed = true;
        Ok(self.peer_paired)
    }
}

enum Worker {
    Msg2(Box<HandshakeState>),
    /// `commit`: the main's name and commitment, once its `Hello` is in.
    Talk(Box<Talk>, Option<(String, Key)>),
    Dead,
}

/// The worker's side. Its user made the code, which its screen shows.
pub struct WorkerPairing {
    state: Worker,
    hello: WorkerHello,
    nonce: Key,
}

impl WorkerPairing {
    /// Message 1, to the main the user picked. `ephemeral` and `nonce`: fresh random bytes.
    pub fn start(
        keys: &Keypair,
        code: &PairingCode,
        ephemeral: Key,
        nonce: Key,
        hello: WorkerHello,
    ) -> Result<(Self, Vec<u8>), Error> {
        let mut hs = noise::handshake(PAIR, keys, ephemeral, Some(&code.psk()), None, true)?;
        let msg1 = noise::write(&mut hs)?;
        Ok((Self { state: Worker::Msg2(Box::new(hs)), hello, nonce }, msg1))
    }

    /// One frame from the main. An error ends the pairing.
    pub fn read(&mut self, frame: &[u8], now: u64) -> Result<Step, Error> {
        match std::mem::replace(&mut self.state, Worker::Dead) {
            Worker::Msg2(mut hs) => {
                noise::read(&mut hs, frame)?;
                let mut send = noise::write(&mut hs)?;
                let mut session = Session::new(*hs)?;
                send.extend(session.seal(&PairToMain::Request { hello: self.hello.clone() })?);
                self.state = Worker::Talk(Box::new(Talk::new(session, self.nonce)), None);
                Ok(Step::send(send))
            }
            Worker::Talk(mut t, mut main) => {
                let step = Self::talk(&mut t, &mut main, frame, now)?;
                self.state = Worker::Talk(t, main);
                Ok(step)
            }
            Worker::Dead => Err(Error::Closed),
        }
    }

    fn talk(t: &mut Talk, main: &mut Option<(String, Key)>, frame: &[u8], now: u64) -> Result<Step, Error> {
        match t.session.open_whole(frame)? {
            PairToWorker::Hello { name, commit } if main.is_none() => {
                *main = Some((name, commit));
                Ok(Step::send(t.session.seal(&PairToMain::Nonce { nonce: t.nonce })?))
            }
            PairToWorker::Reveal { nonce } if !t.compared => {
                let Some((name, commit)) = main.clone() else { return Err(Error::Malformed) };
                if noise::commit(&nonce) != commit {
                    return Err(Error::HashMismatch);
                }
                t.compared = true;
                let digits = noise::digits(&t.session.hash(), &nonce, &t.nonce);
                Ok(Step::notice(Notice::Main { digits, name }))
            }
            // The main pairs only after the worker allowed.
            PairToWorker::Confirm { hash } if t.sent => {
                t.got_confirm(hash)?;
                Ok(Step::notice(Notice::Commit(t.pin(now))))
            }
            PairToWorker::Paired => Ok(if t.got_paired()? { Step::notice(Notice::Paired) } else { Step::default() }),
            PairToWorker::Reject => Err(Error::Rejected),
            _ => Err(Error::Malformed),
        }
    }

    /// The worker's user pressed Allow, having compared.
    pub fn allow(&mut self) -> Result<Step, Error> {
        let Worker::Talk(t, _) = &mut self.state else { return Err(Error::Closed) };
        if !t.compared || t.sent {
            return Err(Error::NotYet);
        }
        t.sent = true;
        let hash = t.session.hash();
        Ok(Step::send(t.session.seal(&PairToMain::Confirm { hash })?))
    }

    /// The worker's user pressed Reject: the code is burned.
    pub fn reject(&mut self) -> Vec<u8> {
        let sent = match &mut self.state {
            Worker::Talk(t, _) => t.session.seal(&PairToMain::Reject).unwrap_or_default(),
            _ => Vec::new(),
        };
        self.state = Worker::Dead;
        sent
    }

    /// The pin of `Notice::Commit` is written.
    pub fn committed(&mut self) -> Result<Step, Error> {
        let Worker::Talk(t, _) = &mut self.state else { return Err(Error::Closed) };
        let done = t.commit()?;
        let send = t.session.seal(&PairToMain::Paired)?;
        Ok(Step { send, notice: done.then_some(Notice::Paired) })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Window {
    Open,
    Held(ConnId),
    Spent,
}

/// The main's pairing window: the code its user typed, two minutes, one candidate.
pub struct PairingWindow {
    psk: Key,
    closes: u64,
    state: Window,
}

impl PairingWindow {
    pub fn open(code: &PairingCode, now: u64) -> Self {
        Self { psk: code.psk(), closes: now + WINDOW_MS, state: Window::Open }
    }

    /// Still takes handshakes: not run out, the code not spent.
    pub fn is_open(&self, now: u64) -> bool {
        now < self.closes && self.state == Window::Open
    }

    /// The code is spent: used, burned or run out. A new pairing needs a new code.
    pub fn is_spent(&self, now: u64) -> bool {
        now >= self.closes || self.state == Window::Spent
    }

    /// A new connection's handshake, as the main named `name`. `ephemeral` and `nonce`: fresh
    /// random bytes.
    pub fn accept(
        &self,
        conn: ConnId,
        keys: &Keypair,
        ephemeral: Key,
        nonce: Key,
        name: &str,
        now: u64,
    ) -> Result<MainPairing, Error> {
        self.usable(now)?;
        let hs = noise::handshake(PAIR, keys, ephemeral, Some(&self.psk), None, false)?;
        Ok(MainPairing { conn, name: name.to_string(), nonce, state: Main::Msg1(hs) })
    }

    fn usable(&self, now: u64) -> Result<(), Error> {
        if now >= self.closes {
            Err(Error::Expired)
        } else if self.state != Window::Open {
            Err(Error::Spent)
        } else {
            Ok(())
        }
    }

    /// The candidate's own connection may go on; every other is refused.
    fn check(&mut self, conn: ConnId, now: u64) -> Result<(), Error> {
        if now >= self.closes {
            self.state = Window::Spent;
            return Err(Error::Expired);
        }
        match self.state {
            Window::Held(c) if c == conn => Ok(()),
            _ => Err(Error::Spent),
        }
    }

    fn hold(&mut self, conn: ConnId, now: u64) -> Result<(), Error> {
        self.usable(now)?;
        self.state = Window::Held(conn);
        Ok(())
    }

    fn burn(&mut self) {
        self.state = Window::Spent;
    }
}

enum Main {
    Msg1(HandshakeState),
    Msg3(HandshakeState),
    /// `hello`: the worker's request, until its nonce is in.
    Talk(Box<Talk>, Option<WorkerHello>),
    Dead,
}

/// The main's side of one connection in a pairing window.
pub struct MainPairing {
    conn: ConnId,
    name: String,
    nonce: Key,
    state: Main,
}

impl MainPairing {
    /// One frame from the worker. An error ends this connection; once it is the held candidate's,
    /// it burns the code. A wrong code (`Error::Noise` at message 3) leaves the window as it was.
    pub fn read(&mut self, window: &mut PairingWindow, frame: &[u8], now: u64) -> Result<Step, Error> {
        match std::mem::replace(&mut self.state, Main::Dead) {
            Main::Msg1(mut hs) => {
                window.usable(now)?;
                noise::read(&mut hs, frame)?;
                let send = noise::write(&mut hs)?;
                self.state = Main::Msg3(hs);
                Ok(Step::send(send))
            }
            Main::Msg3(mut hs) => {
                noise::read(&mut hs, frame)?;
                window.hold(self.conn, now)?;
                match Session::new(hs) {
                    Ok(session) => {
                        self.state = Main::Talk(Box::new(Talk::new(session, self.nonce)), None);
                        Ok(Step::default())
                    }
                    Err(e) => {
                        window.burn();
                        Err(e)
                    }
                }
            }
            Main::Talk(mut t, mut hello) => {
                match window.check(self.conn, now).and_then(|()| self.talk(&mut t, &mut hello, window, frame)) {
                    Ok(step) => {
                        self.state = Main::Talk(t, hello);
                        Ok(step)
                    }
                    Err(e) => {
                        window.burn();
                        Err(e)
                    }
                }
            }
            Main::Dead => Err(Error::Closed),
        }
    }

    fn talk(
        &self,
        t: &mut Talk,
        hello: &mut Option<WorkerHello>,
        window: &mut PairingWindow,
        frame: &[u8],
    ) -> Result<Step, Error> {
        match t.session.open_whole(frame)? {
            PairToMain::Request { hello: h } if hello.is_none() && !t.compared => {
                *hello = Some(h);
                let commit = noise::commit(&t.nonce);
                Ok(Step::send(t.session.seal(&PairToWorker::Hello { name: self.name.clone(), commit })?))
            }
            PairToMain::Nonce { nonce } if !t.compared => {
                let h = hello.take().ok_or(Error::Malformed)?;
                t.compared = true;
                let digits = noise::digits(&t.session.hash(), &t.nonce, &nonce);
                let send = t.session.seal(&PairToWorker::Reveal { nonce: t.nonce })?;
                Ok(Step { send, notice: Some(Notice::Worker { digits, hello: h }) })
            }
            PairToMain::Confirm { hash } => {
                t.got_confirm(hash)?;
                Ok(Step::notice(Notice::Allowed))
            }
            PairToMain::Paired => Ok(if t.got_paired()? {
                window.burn();
                Step::notice(Notice::Paired)
            } else {
                Step::default()
            }),
            PairToMain::Reject => Err(Error::Rejected),
            _ => Err(Error::Malformed),
        }
    }

    /// The main's user pressed Pair: only after the worker's Allow.
    pub fn pair(&mut self, window: &mut PairingWindow, now: u64) -> Result<Step, Error> {
        let Main::Talk(t, _) = &mut self.state else { return Err(Error::Closed) };
        if !t.got || t.sent {
            return Err(Error::NotYet);
        }
        if let Err(e) = window.check(self.conn, now) {
            self.state = Main::Dead;
            return Err(e);
        }
        t.sent = true;
        let hash = t.session.hash();
        let send = t.session.seal(&PairToWorker::Confirm { hash })?;
        Ok(Step { send, notice: Some(Notice::Commit(t.pin(now))) })
    }

    /// The main's user pressed Reject (or closed the panel): the code is burned.
    pub fn reject(&mut self, window: &mut PairingWindow) -> Vec<u8> {
        let sent = match &mut self.state {
            Main::Talk(t, _) => {
                window.burn();
                t.session.seal(&PairToWorker::Reject).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        self.state = Main::Dead;
        sent
    }

    /// The pin of `Notice::Commit` is written.
    pub fn committed(&mut self, window: &mut PairingWindow) -> Result<Step, Error> {
        let Main::Talk(t, _) = &mut self.state else { return Err(Error::Closed) };
        let done = t.commit()?;
        let send = t.session.seal(&PairToWorker::Paired)?;
        if done {
            window.burn();
        }
        Ok(Step { send, notice: done.then_some(Notice::Paired) })
    }
}
