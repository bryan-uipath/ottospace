//! Remote workers' link (`docs/ai/remote-workers/plan.md`): the frames and their limits, the Noise
//! handshakes (`XXpsk3` to pair, `IK` after), the pairing rules, the pairing code and the wire
//! messages. Pure: the shell owns the sockets, and passes the time and every random byte in.

pub mod code;
pub mod frame;
pub mod limits;
pub mod msg;
mod noise;
pub mod pairing;
pub mod reconnect;

pub use noise::{Keypair, PROLOGUE, Session};

/// A Curve25519 public key, or a handshake hash: 32 bytes.
pub type Key = [u8; 32];

/// What an approval is bound to: BLAKE2s of the request's whole payload.
pub fn digest(payload: &[u8]) -> Key {
    noise::blake2s(&[b"ottospace-approval", payload])
}

/// Why a frame, handshake or session failed. Every error but `NotYet` ends its connection, and
/// an outgoing message `Session::seal` refused before any frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a frame, not a message of this protocol, or one out of turn.
    Malformed,
    /// A message over `frame::MAX_MESSAGE`, refused before it was put together.
    TooLarge,
    /// A handshake or frame failed its check: a wrong code, a replayed or altered frame.
    Noise,
    /// The pairing code is spent: another candidate holds it, or it was burned.
    Spent,
    /// The pairing window ran out.
    Expired,
    /// A reconnecting key with no pin.
    UnknownPeer,
    /// The peer confirmed another handshake than this one.
    HashMismatch,
    /// The other side's user rejected the pairing.
    Rejected,
    /// The session already failed.
    Closed,
    /// Asked out of order: the main's Pair before the worker's Allow. The connection stays.
    NotYet,
}
