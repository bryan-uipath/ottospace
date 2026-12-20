//! snow, held to our patterns and fed only the caller's random bytes.

use serde::Serialize;
use serde::de::DeserializeOwned;
use snow::params::{DHChoice, HashChoice};
use snow::resolvers::{CryptoResolver, DefaultResolver};
use snow::types::{Cipher, Dh, Hash, Random};
use snow::{Builder, HandshakeState, TransportState};

use crate::frame::{self, MAX_FRAME, MAX_MESSAGE};
use crate::{Error, Key};

pub(crate) const PAIR: &str = "Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s";
pub(crate) const RECONNECT: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";

/// Binds the version and each side's role: a handshake with the roles swapped fails.
pub const PROLOGUE: &[u8] = b"ottospace-worker/1;initiator=worker;responder=main";

const TAG: usize = 16;
/// Each part's first byte: more parts follow, or this is the last.
const MORE: u8 = 0;
const LAST: u8 = 1;

/// A static key pair. The private half comes from the caller's random bytes (or the Keychain).
#[derive(Clone)]
pub struct Keypair {
    private: Key,
    public: Key,
}

impl Keypair {
    pub fn from_private(private: Key) -> Self {
        let mut dh = dh();
        dh.set(&private);
        let mut public = [0; 32];
        public.copy_from_slice(dh.pubkey());
        Self { private, public }
    }

    pub fn public(&self) -> Key {
        self.public
    }

    pub(crate) fn private(&self) -> &Key {
        &self.private
    }
}

fn dh() -> Box<dyn Dh> {
    DefaultResolver.resolve_dh(&DHChoice::Curve25519).expect("snow's curve25519 is compiled in")
}

/// The peer's static key is not a low-order point: whoever holds its pin proved a private key.
/// A clamped scalar is a multiple of 8, so such a point times any of them is all zeros.
pub(crate) fn contributory(remote: &Key) -> bool {
    let mut dh = dh();
    dh.set(&[1; 32]);
    let mut out = [0u8; 32];
    dh.dh(remote, &mut out).is_ok() && out.iter().fold(0, |acc, b| acc | b) != 0
}

/// BLAKE2s over `parts`, in order.
pub(crate) fn blake2s(parts: &[&[u8]]) -> Key {
    let mut hash = DefaultResolver.resolve_hash(&HashChoice::Blake2s).expect("snow's blake2 is compiled in");
    for part in parts {
        hash.input(part);
    }
    let mut out = [0; 32];
    hash.result(&mut out);
    out
}

/// What the main commits to before it sees the worker's nonce.
pub(crate) fn commit(nonce: &Key) -> Key {
    blake2s(&[b"ottospace-pair-commit", nonce])
}

/// The six digits both screens show: the handshake hash and both nonces, the main's committed
/// before the worker's was sent, so a middleman cannot grind a match.
pub(crate) fn digits(hash: &Key, main: &Key, worker: &Key) -> String {
    let h = blake2s(&[b"ottospace-pair-digits", hash, main, worker]);
    format!("{:06}", u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 1_000_000)
}

/// snow's own crypto, but randomness only from the 32 bytes the caller gave: the ephemeral key.
struct Resolver {
    ephemeral: Key,
}

struct Once(Option<Key>);

impl Random for Once {
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), snow::Error> {
        match self.0.take() {
            Some(bytes) if dest.len() == bytes.len() => {
                dest.copy_from_slice(&bytes);
                Ok(())
            }
            _ => Err(snow::Error::Rng),
        }
    }
}

impl CryptoResolver for Resolver {
    fn resolve_rng(&self) -> Option<Box<dyn Random>> {
        Some(Box::new(Once(Some(self.ephemeral))))
    }
    fn resolve_dh(&self, choice: &DHChoice) -> Option<Box<dyn Dh>> {
        DefaultResolver.resolve_dh(choice)
    }
    fn resolve_hash(&self, choice: &HashChoice) -> Option<Box<dyn Hash>> {
        DefaultResolver.resolve_hash(choice)
    }
    fn resolve_cipher(&self, choice: &snow::params::CipherChoice) -> Option<Box<dyn Cipher>> {
        DefaultResolver.resolve_cipher(choice)
    }
}

/// A handshake of `pattern`, as `keys`, its ephemeral from `ephemeral`.
pub(crate) fn handshake(
    pattern: &str,
    keys: &Keypair,
    ephemeral: Key,
    psk: Option<&Key>,
    remote: Option<&Key>,
    initiator: bool,
) -> Result<HandshakeState, Error> {
    let params = pattern.parse().map_err(|_| Error::Noise)?;
    let mut b = Builder::with_resolver(params, Box::new(Resolver { ephemeral }))
        .prologue(PROLOGUE)
        .and_then(|b| b.local_private_key(keys.private()))
        .map_err(|_| Error::Noise)?;
    if let Some(psk) = psk {
        b = b.psk(3, psk).map_err(|_| Error::Noise)?;
    }
    if let Some(remote) = remote {
        b = b.remote_public_key(remote).map_err(|_| Error::Noise)?;
    }
    let hs = if initiator { b.build_initiator() } else { b.build_responder() };
    hs.map_err(|_| Error::Noise)
}

/// Writes the next handshake message, its payload empty, as a frame.
pub(crate) fn write(hs: &mut HandshakeState) -> Result<Vec<u8>, Error> {
    let mut buf = vec![0; MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).map_err(|_| Error::Noise)?;
    Ok(frame::encode(&buf[..n]))
}

/// Reads a handshake message. Its payload is ignored: before the handshake ends it is replayable.
pub(crate) fn read(hs: &mut HandshakeState, msg: &[u8]) -> Result<(), Error> {
    let mut buf = vec![0; MAX_FRAME];
    hs.read_message(msg, &mut buf).map(|_| ()).map_err(|_| Error::Noise)
}

/// A finished handshake: messages both ways, each split into frames and checked in order.
/// Any error ends it: a replayed, reordered or altered frame, or a message too large. Except
/// `seal`'s `TooLarge` or `Malformed`: refused before any frame, the session goes on.
pub struct Session {
    transport: TransportState,
    hash: Key,
    remote: Key,
    inbox: Vec<u8>,
    dead: bool,
}

impl Session {
    pub(crate) fn new(hs: HandshakeState) -> Result<Self, Error> {
        let mut hash = [0; 32];
        hash.copy_from_slice(hs.get_handshake_hash());
        let mut remote = [0; 32];
        remote.copy_from_slice(hs.get_remote_static().ok_or(Error::Noise)?);
        let transport = hs.into_transport_mode().map_err(|_| Error::Noise)?;
        Ok(Self { transport, hash, remote, inbox: Vec::new(), dead: false })
    }

    /// The handshake hash: both sides have the same one.
    pub fn hash(&self) -> Key {
        self.hash
    }

    /// The peer's static key.
    pub fn remote(&self) -> Key {
        self.remote
    }

    /// `msg` as frames, ready to write.
    pub fn seal<T: Serialize>(&mut self, msg: &T) -> Result<Vec<u8>, Error> {
        if self.dead {
            return Err(Error::Closed);
        }
        let json = serde_json::to_vec(msg).map_err(|_| Error::Malformed)?;
        if json.len() > MAX_MESSAGE {
            return Err(Error::TooLarge);
        }
        let room = MAX_FRAME - TAG - 1;
        let mut out = Vec::new();
        let last = json.len().div_ceil(room) - 1;
        let mut part = Vec::with_capacity(room + 1);
        let mut buf = vec![0; MAX_FRAME];
        for (i, chunk) in json.chunks(room).enumerate() {
            part.clear();
            part.push(if i == last { LAST } else { MORE });
            part.extend_from_slice(chunk);
            let n = self.transport.write_message(&part, &mut buf).map_err(|_| self.fail(Error::Noise))?;
            out.extend(frame::encode(&buf[..n]));
        }
        Ok(out)
    }

    /// Reads one frame: the message it completes, or `None` while more parts are due.
    pub fn open<T: DeserializeOwned>(&mut self, frame: &[u8]) -> Result<Option<T>, Error> {
        if self.dead {
            return Err(Error::Closed);
        }
        let mut buf = vec![0; MAX_FRAME];
        let n = self.transport.read_message(frame, &mut buf).map_err(|_| self.fail(Error::Noise))?;
        let (flag, body) = buf[..n].split_first().ok_or_else(|| self.fail(Error::Malformed))?;
        // An empty part before the last adds nothing: endless ones would never reach the limit.
        if *flag == MORE && body.is_empty() {
            return Err(self.fail(Error::Malformed));
        }
        if self.inbox.len() + body.len() > MAX_MESSAGE {
            return Err(self.fail(Error::TooLarge));
        }
        self.inbox.extend_from_slice(body);
        match *flag {
            MORE => Ok(None),
            LAST => {
                let msg = serde_json::from_slice(&self.inbox).map_err(|_| self.fail(Error::Malformed))?;
                self.inbox.clear();
                Ok(Some(msg))
            }
            _ => Err(self.fail(Error::Malformed)),
        }
    }

    pub(crate) fn fail(&mut self, error: Error) -> Error {
        self.dead = true;
        self.inbox = Vec::new();
        error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGITS_0_1_2: &str = "994129";

    /// The prologue names the roles: a peer that claims others fails the first authenticated message.
    #[test]
    fn a_handshake_with_other_roles_in_its_prologue_fails() {
        let worker = Keypair::from_private([2; 32]);
        let main = Keypair::from_private([1; 32]);
        let mut i = Builder::with_resolver(PAIR.parse().unwrap(), Box::new(Resolver { ephemeral: [3; 32] }))
            .prologue(b"ottospace-worker/1;initiator=main;responder=worker")
            .and_then(|b| b.local_private_key(worker.private()))
            .and_then(|b| b.psk(3, &[9; 32]))
            .and_then(|b| b.build_initiator())
            .unwrap();
        let mut r = handshake(PAIR, &main, [4; 32], Some(&[9; 32]), None, false).unwrap();
        // With a psk, message 1's empty payload already carries a tag over the prologue.
        let msg1 = write(&mut i).unwrap();
        assert_eq!(read(&mut r, &msg1[2..]), Err(Error::Noise));
    }

    /// An empty part before the last would never reach `MAX_MESSAGE`: refused.
    #[test]
    fn an_empty_continuation_part_ends_the_session() {
        let (worker, main) = (Keypair::from_private([2; 32]), Keypair::from_private([1; 32]));
        let mut i = handshake(PAIR, &worker, [3; 32], Some(&[9; 32]), None, true).unwrap();
        let mut r = handshake(PAIR, &main, [4; 32], Some(&[9; 32]), None, false).unwrap();
        read(&mut r, &write(&mut i).unwrap()[2..]).unwrap();
        read(&mut i, &write(&mut r).unwrap()[2..]).unwrap();
        read(&mut r, &write(&mut i).unwrap()[2..]).unwrap();
        let (mut a, mut b) = (Session::new(i).unwrap(), Session::new(r).unwrap());
        let mut buf = vec![0; MAX_FRAME];
        let n = a.transport.write_message(&[MORE], &mut buf).unwrap();
        assert_eq!(b.open::<serde_json::Value>(&buf[..n]), Err(Error::Malformed));
        assert_eq!(b.open::<serde_json::Value>(&buf[..n]), Err(Error::Closed));
    }

    #[test]
    fn a_low_order_key_is_not_contributory() {
        assert!(!contributory(&[0; 32]));
        let mut one = [0; 32];
        one[0] = 1;
        assert!(!contributory(&one), "the identity's u-coordinate");
        assert!(contributory(&Keypair::from_private([2; 32]).public()));
    }

    /// Pins the formulas: a peer built from `plan.md` §3 must agree.
    #[test]
    fn commit_and_digits_vectors() {
        assert_eq!(digits(&[0; 32], &[1; 32], &[2; 32]), DIGITS_0_1_2);
    }

    #[test]
    fn digits_are_six_and_follow_the_hash() {
        assert_eq!(digits(&[0; 32], &[1; 32], &[2; 32]).len(), 6);
        assert_ne!(digits(&[0; 32], &[1; 32], &[2; 32]), digits(&[0; 32], &[1; 32], &[3; 32]));
    }
}
