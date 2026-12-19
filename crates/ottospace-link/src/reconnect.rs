//! After pairing (`plan.md` §4): the worker dials with `IK` and the main's pinned key. The main
//! ends a handshake from a key it has not pinned and acts on nothing in message 1 (replayable).
//! The worker's first message is `Hello`; its pin is reconciled with the main's, and only then is
//! the session released for jobs: a pending pin authorizes nothing but this.

use snow::HandshakeState;

use crate::msg::{Hello, ToMain, ToWorker};
use crate::noise::{self, Keypair, RECONNECT, Session};
use crate::pairing::{Pin, PinState};
use crate::{Error, Key};

/// The worker's side.
pub struct Dial {
    hs: HandshakeState,
}

impl Dial {
    /// Message 1, to the main whose pin this is. A lapsed pin is `Expired`: pair again.
    pub fn start(keys: &Keypair, main: &Pin, ephemeral: Key, now: u64) -> Result<(Self, Vec<u8>), Error> {
        if main.lapsed(now) {
            return Err(Error::Expired);
        }
        let mut hs = noise::handshake(RECONNECT, keys, ephemeral, None, Some(&main.peer), true)?;
        let msg1 = noise::write(&mut hs)?;
        Ok((Self { hs }, msg1))
    }

    /// Message 2; sends `hello`, which carries the pin's pairing and state.
    pub fn finish(mut self, frame: &[u8], hello: &Hello) -> Result<(Dialed, Vec<u8>), Error> {
        noise::read(&mut self.hs, frame)?;
        let mut session = Session::new(self.hs)?;
        let send = session.seal(&ToMain::Hello(hello.clone()))?;
        Ok((Dialed { session }, send))
    }
}

/// The worker waits for `Welcome`.
pub struct Dialed {
    session: Session,
}

pub enum Welcomed {
    /// More parts are due.
    More(Dialed),
    /// The pin is active (mark it so, if it was pending), and jobs may flow.
    Paired(Session),
    /// The main has another pairing, or the pin lapsed meanwhile: discard it and pair again.
    RePair,
}

impl Dialed {
    /// `pin`: the worker's pin of the main, rechecked here: it may lapse during the handshake.
    pub fn read(mut self, frame: &[u8], pin: &Pin, now: u64) -> Result<Welcomed, Error> {
        match self.session.open(frame)? {
            None => Ok(Welcomed::More(self)),
            Some(ToWorker::Welcome { paired: true }) if !pin.lapsed(now) => Ok(Welcomed::Paired(self.session)),
            Some(ToWorker::Welcome { .. }) => Ok(Welcomed::RePair),
            Some(_) => Err(self.session.fail(Error::Malformed)),
        }
    }
}

/// The main's side.
pub struct Accept {
    hs: HandshakeState,
}

impl Accept {
    pub fn new(keys: &Keypair, ephemeral: Key) -> Result<Self, Error> {
        Ok(Self { hs: noise::handshake(RECONNECT, keys, ephemeral, None, None, false)? })
    }

    /// Message 1. `pins` finds a worker's pin by its key; none, or a lapsed one, is `UnknownPeer`,
    /// before any reply. Returns the greeting to finish and message 2.
    pub fn read(
        mut self,
        frame: &[u8],
        now: u64,
        pins: impl Fn(&Key) -> Option<Pin>,
    ) -> Result<(Greeting, Vec<u8>), Error> {
        noise::read(&mut self.hs, frame)?;
        let remote: Key = self.hs.get_remote_static().and_then(|k| k.try_into().ok()).ok_or(Error::Noise)?;
        let pin = pins(&remote).filter(|p| !p.lapsed(now)).ok_or(Error::UnknownPeer)?;
        let msg2 = noise::write(&mut self.hs)?;
        Ok((Greeting { session: Session::new(self.hs)?, pin }, msg2))
    }
}

/// The main waits for the worker's `Hello`.
pub struct Greeting {
    session: Session,
    pin: Pin,
}

pub enum Greeted {
    /// More parts are due.
    More(Greeting),
    /// `send` is the `Welcome`. `session`: for jobs, unless `RePair`.
    Done { hello: Hello, reconciled: Reconciled, send: Vec<u8>, session: Option<Session> },
}

impl Greeting {
    /// `pins` as in `Accept::read`, asked again: a pin removed since message 1 gets no session.
    pub fn read(mut self, frame: &[u8], now: u64, pins: impl Fn(&Key) -> Option<Pin>) -> Result<Greeted, Error> {
        let hello = match self.session.open(frame)? {
            None => return Ok(Greeted::More(self)),
            Some(ToMain::Hello(hello)) => hello,
            Some(_) => return Err(self.session.fail(Error::Malformed)),
        };
        self.pin = pins(&self.session.remote()).ok_or_else(|| self.session.fail(Error::UnknownPeer))?;
        let reconciled =
            if self.pin.lapsed(now) { Reconciled::RePair } else { reconcile(&self.pin, &hello.pairing, hello.pin) };
        let paired = reconciled != Reconciled::RePair;
        let send = self.session.seal(&ToWorker::Welcome { paired })?;
        Ok(Greeted::Done { hello, reconciled, send, session: paired.then_some(self.session) })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reconciled {
    /// Both active, the same pairing.
    Active,
    /// The same pairing, one side still pending (a commit was interrupted): both mark it active.
    Activate,
    /// Another pairing: both discard, and the user pairs again.
    RePair,
}

pub fn reconcile(mine: &Pin, pairing: &Key, theirs: PinState) -> Reconciled {
    if mine.pairing != *pairing {
        Reconciled::RePair
    } else if mine.state == PinState::Active && theirs == PinState::Active {
        Reconciled::Active
    } else {
        Reconciled::Activate
    }
}
