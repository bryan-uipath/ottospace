//! WebSocket (RFC 6455), as much as the transport needs: the handshake's key, text frames out,
//! a client's masked frames in, ping, pong and close. No extensions.

use std::io::{self, Read, Write};

/// The most bytes of one message from a device, its frames joined; and from the Mac.
pub const MAX_MESSAGE: usize = 64 << 10;
const MAX_FROM_MAC: usize = 16 << 20;

const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// `Sec-WebSocket-Accept` for a client's `Sec-WebSocket-Key`.
pub fn accept(key: &str) -> String {
    base64(&sha1(format!("{}{GUID}", key.trim()).as_bytes()))
}

/// The handshake's reply.
pub fn upgrade(key: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        accept(key)
    )
    .into_bytes()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong,
    Close,
}

pub const TEXT: u8 = 1;
pub const BINARY: u8 = 2;
pub const CLOSE: u8 = 8;
pub const PING: u8 = 9;
pub const PONG: u8 = 10;
/// A close's code for a frame the protocol does not allow.
pub const PROTOCOL_ERROR: u16 = 1002;

/// One whole frame of `opcode`; masked with `mask` (a client's frames must be).
pub fn frame(opcode: u8, payload: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
    let mut out = vec![0x80 | opcode];
    let bit = if mask.is_some() { 0x80 } else { 0 };
    match payload.len() {
        n if n < 126 => out.push(bit | n as u8),
        n if n <= 0xffff => {
            out.push(bit | 126);
            out.extend((n as u16).to_be_bytes());
        }
        n => {
            out.push(bit | 127);
            out.extend((n as u64).to_be_bytes());
        }
    }
    match mask {
        Some(key) => {
            out.extend(key);
            out.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
        }
        None => out.extend(payload),
    }
    out
}

pub fn write_text(to: &mut impl Write, text: &str) -> io::Result<()> {
    to.write_all(&frame(TEXT, text.as_bytes(), None))?;
    to.flush()
}

/// Reads messages from a peer, a message's fragments joined; a ping or close between them comes
/// first, the message's fragments kept.
pub struct Reader<R> {
    inner: R,
    partial: Option<(u8, Vec<u8>)>,
}

impl<R: Read> Reader<R> {
    pub fn new(inner: R) -> Self {
        Self { inner, partial: None }
    }

    pub fn get_ref(&self) -> &R {
        &self.inner
    }

    /// The next message. `masked`: the peer is a client, whose frames must carry a mask.
    pub fn read(&mut self, masked: bool) -> io::Result<Message> {
        let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_string());
        let from = &mut self.inner;
        loop {
            let mut head = [0u8; 2];
            from.read_exact(&mut head)?;
            let (fin, opcode) = (head[0] & 0x80 != 0, head[0] & 0x0f);
            if head[0] & 0x70 != 0 {
                return Err(bad("reserved bits set"));
            }
            if (head[1] & 0x80 != 0) != masked {
                return Err(bad("wrong masking"));
            }
            // A length in the fewest bytes that hold it, as RFC 6455 §5.2 asks: 126 two, 127 eight.
            let len = match head[1] & 0x7f {
                126 => {
                    let mut n = [0u8; 2];
                    from.read_exact(&mut n)?;
                    Some(u16::from_be_bytes(n) as u64).filter(|n| *n >= 126)
                }
                127 => {
                    let mut n = [0u8; 8];
                    from.read_exact(&mut n)?;
                    Some(u64::from_be_bytes(n)).filter(|n| *n > 0xffff && *n >> 63 == 0)
                }
                n => Some(n as u64),
            };
            let len = len.ok_or_else(|| bad("length not in its fewest bytes"))?;
            // A control frame (close, ping, pong) stands alone: whole, 125 bytes at most.
            let control = opcode & 0x8 != 0;
            if control && (!fin || len > 125) {
                return Err(bad("bad control frame"));
            }
            let have = match control {
                true => 0,
                false => self.partial.as_ref().map_or(0, |(_, bytes)| bytes.len()),
            };
            let most = if masked { MAX_MESSAGE } else { MAX_FROM_MAC };
            if len > (most - have.min(most)) as u64 {
                return Err(bad("message too long"));
            }
            let mut key = [0u8; 4];
            if masked {
                from.read_exact(&mut key)?;
            }
            let mut payload = vec![0u8; len as usize];
            from.read_exact(&mut payload)?;
            if masked {
                payload.iter_mut().enumerate().for_each(|(i, b)| *b ^= key[i % 4]);
            }
            match opcode {
                // A close's payload is empty, or a two-byte code and its reason.
                CLOSE if payload.len() == 1 => return Err(bad("a close of one byte")),
                CLOSE => return Ok(Message::Close),
                PING => return Ok(Message::Ping(payload)),
                PONG => return Ok(Message::Pong),
                0 => match self.partial.as_mut() {
                    Some((_, bytes)) => bytes.extend(payload),
                    None => return Err(bad("continuation with no message")),
                },
                TEXT | BINARY if self.partial.is_none() => self.partial = Some((opcode, payload)),
                _ => return Err(bad("unexpected opcode")),
            }
            if fin && let Some((opcode, bytes)) = self.partial.take() {
                return match opcode {
                    TEXT => String::from_utf8(bytes).map(Message::Text).map_err(|_| bad("text not UTF-8")),
                    _ => Ok(Message::Binary(bytes)),
                };
            }
        }
    }
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            match i <= chunk.len() {
                true => out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char),
                false => out.push('='),
            }
        }
    }
    out
}

/// SHA-1, for the handshake's key alone (RFC 6455 names it; nothing here relies on it for secrecy).
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend((data.len() as u64 * 8).to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5A827999),
                20..40 => (b ^ c ^ d, 0x6ED9EBA1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_handshake_key_is_the_rfcs() {
        // RFC 6455 §1.3's example.
        assert_eq!(accept("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"a"), "YQ==");
        let hex: String = sha1(b"abc").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn a_masked_message_in_fragments_reads_whole() {
        let key = Some([1, 2, 3, 4]);
        let mut first = frame(TEXT, b"hel", key);
        first[0] &= 0x7f; // not the last
        let mut bytes = first;
        bytes.extend(frame(PING, b"", key));
        bytes.extend(frame(0, b"lo", key));
        let mut from = Reader::new(bytes.as_slice());
        assert_eq!(from.read(true).unwrap(), Message::Ping(vec![]));
        assert_eq!(from.read(true).unwrap(), Message::Text("hello".into()));
        // A long one, as the server writes it.
        let long = "x".repeat(70_000);
        let bytes = frame(TEXT, long.as_bytes(), None);
        assert_eq!(Reader::new(bytes.as_slice()).read(false).unwrap(), Message::Text(long.clone()));
    }

    #[test]
    fn an_unmasked_client_frame_or_a_long_message_is_refused() {
        assert!(Reader::new(frame(TEXT, b"hi", None).as_slice()).read(true).is_err());
        let long = vec![b'x'; MAX_MESSAGE + 1];
        assert!(Reader::new(frame(TEXT, &long, Some([0; 4])).as_slice()).read(true).is_err());
        assert_eq!(Reader::new(frame(CLOSE, b"", Some([0; 4])).as_slice()).read(true).unwrap(), Message::Close);
        // A control frame: whole and short, whatever a message's fragments hold.
        let key = Some([0; 4]);
        assert!(Reader::new(frame(PING, &[0; 126], key).as_slice()).read(true).is_err());
        let mut split = frame(PING, b"", key);
        split[0] &= 0x7f;
        assert!(Reader::new(split.as_slice()).read(true).is_err());
        let mut full = frame(TEXT, &vec![b'x'; MAX_MESSAGE], key);
        full[0] &= 0x7f;
        full.extend(frame(PING, b"p", key));
        full.extend(frame(0, b"", key));
        let mut from = Reader::new(full.as_slice());
        assert_eq!(from.read(true).unwrap(), Message::Ping(b"p".to_vec()));
        assert!(matches!(from.read(true).unwrap(), Message::Text(text) if text.len() == MAX_MESSAGE));
    }

    #[test]
    fn a_length_in_more_bytes_than_it_needs_or_a_close_of_one_byte_is_a_protocol_error() {
        let protocol = |bytes: &[u8]| Reader::new(bytes).read(false).map_err(|e| e.kind());
        // 5 bytes said in two, and in eight; 200 in eight; a length with its top bit set.
        assert_eq!(protocol(&[0x81, 126, 0, 5, b'h', b'e', b'l', b'l', b'o']), Err(io::ErrorKind::InvalidData));
        let mut eight = vec![0x81, 127];
        eight.extend(5u64.to_be_bytes());
        eight.extend(b"hello");
        assert_eq!(protocol(&eight), Err(io::ErrorKind::InvalidData));
        let mut long = vec![0x81, 127];
        long.extend(200u64.to_be_bytes());
        long.extend([b'x'; 200]);
        assert_eq!(protocol(&long), Err(io::ErrorKind::InvalidData));
        let mut top = vec![0x81, 127];
        top.extend((1u64 << 63 | 0x1_0000).to_be_bytes());
        assert_eq!(protocol(&top), Err(io::ErrorKind::InvalidData));
        // As the writer makes them: read.
        for n in [125, 126, 0xffff, 0x1_0000] {
            assert!(protocol(&frame(TEXT, &vec![b'x'; n], None)).is_ok(), "{n}");
        }
        assert_eq!(protocol(&frame(CLOSE, b"x", None)), Err(io::ErrorKind::InvalidData));
        assert_eq!(protocol(&frame(CLOSE, &1000u16.to_be_bytes(), None)), Ok(Message::Close));
    }
}
