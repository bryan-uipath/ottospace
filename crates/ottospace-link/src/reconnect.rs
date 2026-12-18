//! After pairing (`plan.md` §4): the worker dials with `IK` and the main's pinned key. The main
//! ends a handshake from a key it has not pinned and acts on nothing in message 1 (replayable).
//! The worker's first message is `Hello`; its pin is reconciled with the main's before any job.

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

    /// Message 2: the session. Its first message is `ToMain::Hello`.
    pub fn finish(mut self, frame: &[u8]) -> Result<Session, Error> {
        noise::read(&mut self.hs, frame)?;
        Session::new(self.hs)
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
    /// before any reply. Returns the session, the pin and message 2.
    pub fn read(
        mut self,
        frame: &[u8],
        now: u64,
        pins: impl Fn(&Key) -> Option<Pin>,
    ) -> Result<(Session, Pin, Vec<u8>), Error> {
        noise::read(&mut self.hs, frame)?;
        let remote: Key = self.hs.get_remote_static().and_then(|k| k.try_into().ok()).ok_or(Error::Noise)?;
        let pin = pins(&remote).filter(|p| !p.lapsed(now)).ok_or(Error::UnknownPeer)?;
        let msg2 = noise::write(&mut self.hs)?;
        Ok((Session::new(self.hs)?, pin, msg2))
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

/// The main reads the worker's first message, which must be `Hello`, and answers `Welcome`.
pub fn welcome(session: &mut Session, pin: &Pin, frame: &[u8]) -> Result<(Hello, Reconciled, Vec<u8>), Error> {
    let ToMain::Hello(hello) = session.open_whole(frame)? else { return Err(session.fail(Error::Malformed)) };
    let r = reconcile(pin, &hello.pairing, hello.pin);
    let send = session.seal(&ToWorker::Welcome { paired: r != Reconciled::RePair })?;
    Ok((hello, r, send))
}

/// The worker reads `Welcome`: true, its pin is active; false, discard it and pair again.
pub fn welcomed(session: &mut Session, frame: &[u8]) -> Result<bool, Error> {
    match session.open_whole(frame)? {
        ToWorker::Welcome { paired } => Ok(paired),
        _ => Err(session.fail(Error::Malformed)),
    }
}
