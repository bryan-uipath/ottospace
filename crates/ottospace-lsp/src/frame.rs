//! The protocol's framing: `Content-Length: n`, a blank line, then `n` bytes of JSON. Pure.

/// The longest message read. A completion list of a large project is a few MB.
pub const MAX_BODY: usize = 64 << 20;

/// The longest header read: two short lines are usual.
const MAX_HEADER: usize = 4096;

/// Bytes in, message bodies out, whatever size the reads come in.
#[derive(Debug, Default)]
pub struct Frames {
    held: Vec<u8>,
}

impl Frames {
    pub fn push(&mut self, bytes: &[u8]) {
        self.held.extend_from_slice(bytes);
    }

    /// The next whole body; none until it has all come. An error is for good: where the next
    /// message starts is lost.
    pub fn take(&mut self) -> Result<Option<Vec<u8>>, &'static str> {
        let head = &self.held[..self.held.len().min(MAX_HEADER)];
        let Some(end) = head.windows(4).position(|four| four == b"\r\n\r\n") else {
            return if head.len() == MAX_HEADER { Err("a header too long") } else { Ok(None) };
        };
        let length = std::str::from_utf8(&head[..end])
            .ok()
            .and_then(|head| {
                let mut fields = head.split("\r\n").filter_map(|line| line.split_once(':'));
                fields.find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            })
            .and_then(|(_, length)| length.trim().parse::<usize>().ok())
            .ok_or("a header with no length")?;
        if length > MAX_BODY {
            return Err("a message too long");
        }
        let body = end + 4;
        if self.held.len() - body < length {
            return Ok(None);
        }
        let message = self.held[body..body + length].to_vec();
        self.held.drain(..body + length);
        Ok(Some(message))
    }
}

/// `body` framed.
pub fn framed(body: &str) -> Vec<u8> {
    format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_whole_however_the_bytes_are_cut() {
        let mut bytes = framed(r#"{"a":"é"}"#);
        bytes.extend(b"content-type: x\r\ncontent-length: 2\r\n\r\n{}");
        for size in 1..bytes.len() {
            let (mut frames, mut got) = (Frames::default(), Vec::new());
            for part in bytes.chunks(size) {
                frames.push(part);
                while let Some(body) = frames.take().unwrap() {
                    got.push(String::from_utf8(body).unwrap());
                }
            }
            assert_eq!(got, [r#"{"a":"é"}"#, "{}"], "{size} bytes at a time");
        }
    }

    #[test]
    fn what_is_no_message_is_an_error_not_a_wait() {
        let error = |bytes: &[u8]| {
            let mut frames = Frames::default();
            frames.push(bytes);
            frames.take().unwrap_err()
        };
        assert_eq!(error(b"Hello: there\r\n\r\n"), "a header with no length");
        assert_eq!(error(b"Content-Length: -1\r\n\r\n"), "a header with no length");
        assert_eq!(error(b"Content-Length: 99999999999\r\n\r\n"), "a message too long");
        assert_eq!(error(&[b'x'; MAX_HEADER]), "a header too long");
    }
}
