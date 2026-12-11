//! A device's side, for the command-line test client and the tests: what a headset's app does.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use serde_json::Value;

use crate::ws::{self, Message};

/// The most bytes of a reply's body: a workspace of several screens fits.
pub const MAX_REPLY: usize = 16 << 20;

/// A reply's status line and headers, `http::MAX_HEAD` bytes at most: its status and `Content-Length`.
fn reply_head(reader: &mut impl BufRead) -> io::Result<(u16, usize)> {
    let mut lines = reader.take(crate::http::MAX_HEAD as u64);
    let mut line = || -> io::Result<String> {
        let mut line = String::new();
        if lines.read_line(&mut line)? == 0 || !line.ends_with('\n') {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "a reply's head cut short or too long"));
        }
        Ok(line.trim_end().to_string())
    };
    let status = line()?;
    let code = status.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let mut length = 0;
    loop {
        let line = line()?;
        if line.is_empty() {
            return Ok((code, length));
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
}

/// A Mac's transport, from `http://<host>:<port>/v1/<token>`.
#[derive(Clone, Debug)]
pub struct Client {
    host: String,
    base: String,
}

impl Client {
    pub fn new(url: &str) -> Result<Self, String> {
        let rest = url.strip_prefix("http://").ok_or("the address starts http://")?;
        let (host, path) = rest.split_once('/').ok_or("the address ends /v1/<token>")?;
        let base = format!("/{}", path.trim_end_matches('/'));
        if !base.starts_with("/v1/") || base.matches('/').count() != 2 {
            return Err("the address ends /v1/<token>".into());
        }
        Ok(Self { host: host.into(), base })
    }

    fn connect(&self) -> io::Result<TcpStream> {
        let stream = TcpStream::connect(&self.host)?;
        // Past `say`'s clip and router together.
        stream.set_read_timeout(Some(Duration::from_secs(70)))?;
        Ok(stream)
    }

    /// `GET <path>` under the base: its status and JSON.
    pub fn get(&self, path: &str) -> io::Result<(u16, Value)> {
        self.request("GET", path, None)
    }

    pub fn post(&self, path: &str, body: &Value) -> io::Result<(u16, Value)> {
        self.request("POST", path, Some(body))
    }

    /// `POST <path>` of `bytes` as `kind` (`audio/wav`): its status and JSON.
    pub fn post_bytes(&self, path: &str, kind: &str, bytes: &[u8]) -> io::Result<(u16, Value)> {
        self.send("POST", path, &format!("Content-Type: {kind}\r\n"), bytes)
    }

    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> io::Result<(u16, Value)> {
        self.send(method, path, "", body.map(Value::to_string).unwrap_or_default().as_bytes())
    }

    fn send(&self, method: &str, path: &str, headers: &str, body: &[u8]) -> io::Result<(u16, Value)> {
        let mut stream = self.connect()?;
        let head = format!(
            "{method} {}/{path} HTTP/1.1\r\nHost: {}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
            self.base,
            self.host,
            body.len()
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(body)?;
        let mut reader = BufReader::new(stream);
        let (code, length) = reply_head(&mut reader)?;
        // Bounded before anything is made of the size the peer declared.
        if length > MAX_REPLY {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "a reply too large"));
        }
        let mut bytes = vec![0; length];
        reader.read_exact(&mut bytes)?;
        Ok((code, serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
    }

    /// The `events` WebSocket; `query` its `since=<seq>&epoch=<epoch>`, or empty.
    pub fn events(&self, query: &str) -> io::Result<Events> {
        let mut stream = self.connect()?;
        let query = if query.is_empty() { String::new() } else { format!("?{query}") };
        let head = format!(
            "GET {}/events{query} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            self.base, self.host
        );
        stream.write_all(head.as_bytes())?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let (code, _) = reply_head(&mut reader)?;
        if code != 101 {
            return Err(io::Error::other(format!("no upgrade: {code}")));
        }
        Ok(Events { reader: ws::Reader::new(reader), writer: stream, next_mask: 0x1234_5678 })
    }
}

pub struct Events {
    reader: ws::Reader<BufReader<TcpStream>>,
    writer: TcpStream,
    next_mask: u32,
}

impl Events {
    /// The next message from the Mac, as JSON; pings answered on the way.
    pub fn receive(&mut self) -> io::Result<Value> {
        loop {
            match self.reader.read(false)? {
                Message::Text(text) => return serde_json::from_str(&text).map_err(io::Error::other),
                Message::Ping(payload) => self.send_frame(ws::PONG, &payload)?,
                Message::Close => return Err(io::ErrorKind::ConnectionAborted.into()),
                Message::Binary(_) | Message::Pong => {}
            }
        }
    }

    /// A message to the Mac: `{"op": "input", ...}` or `{"op": "answer", ...}`.
    pub fn send(&mut self, message: &Value) -> io::Result<()> {
        self.send_frame(ws::TEXT, message.to_string().as_bytes())
    }

    fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> io::Result<()> {
        // A client masks its frames; the mask is no secret here.
        self.next_mask = self.next_mask.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.writer.write_all(&ws::frame(opcode, payload, Some(self.next_mask.to_be_bytes())))
    }

    pub fn set_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.reader.get_ref().get_ref().set_read_timeout(timeout)
    }
}
