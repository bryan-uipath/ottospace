//! A frame: a 2-byte big-endian length, then one Noise message of that many bytes.

use crate::Error;

/// A Noise message's limit, its 16-byte tag included.
pub const MAX_FRAME: usize = 65_535;
/// A message put together from parts: larger is refused before more is read.
pub const MAX_MESSAGE: usize = 4 * 1024 * 1024;

pub(crate) fn encode(body: &[u8]) -> Vec<u8> {
    let len = u16::try_from(body.len()).expect("a Noise message fits a frame");
    let mut out = Vec::with_capacity(body.len() + 2);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(body);
    out
}

/// Splits a byte stream into frame bodies. Holds at most one unfinished frame.
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

impl Decoder {
    /// The frames `bytes` completes, in order. An empty frame is malformed: no Noise message is.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
        self.buf.extend_from_slice(bytes);
        let mut frames = Vec::new();
        let mut at = 0;
        while let [hi, lo, ..] = self.buf[at..] {
            let len = usize::from(u16::from_be_bytes([hi, lo]));
            if len == 0 {
                self.buf.clear();
                return Err(Error::Malformed);
            }
            let Some(body) = self.buf.get(at + 2..at + 2 + len) else { break };
            frames.push(body.to_vec());
            at += 2 + len;
        }
        self.buf.drain(..at);
        Ok(frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_split_across_reads_and_joined_in_one() {
        let mut wire = encode(b"abc");
        wire.extend(encode(&[7; 300]));
        let mut d = Decoder::default();
        assert_eq!(d.push(&wire[..1]).unwrap(), Vec::<Vec<u8>>::new());
        assert_eq!(d.push(&wire[1..4]).unwrap(), Vec::<Vec<u8>>::new());
        let rest = d.push(&wire[4..]).unwrap();
        assert_eq!(rest, vec![b"abc".to_vec(), vec![7; 300]]);
        assert!(d.buf.is_empty());
    }

    #[test]
    fn an_empty_frame_is_malformed() {
        assert_eq!(Decoder::default().push(&[0, 0, 1]), Err(Error::Malformed));
    }

    #[test]
    fn the_largest_frame_passes_and_holds_no_more() {
        let wire = encode(&vec![1; MAX_FRAME]);
        let mut d = Decoder::default();
        assert!(d.push(&wire[..MAX_FRAME]).unwrap().is_empty());
        assert_eq!(d.buf.len(), MAX_FRAME);
        assert_eq!(d.push(&wire[MAX_FRAME..]).unwrap()[0].len(), MAX_FRAME);
    }
}
