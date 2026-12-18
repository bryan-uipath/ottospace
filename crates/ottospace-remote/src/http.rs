//! HTTP/1.1 as the transport speaks it: one request per connection, a JSON reply, then close.

use std::io::{BufRead, Read};

/// The most bytes of a request's line and headers, and of its body (a spoken clip's: `wav::MAX_BYTES`).
pub const MAX_HEAD: usize = 16 << 10;
pub const MAX_BODY: usize = 64 << 10;

#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub target: String,
    /// Names lowercased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// Reads one request, its body at most `most` bytes by its line and headers. `Err`: the status to
/// answer (400, 413, 431).
pub fn read(from: &mut impl BufRead, most: impl FnOnce(&Request) -> usize) -> Result<Request, u16> {
    let mut head = 0;
    let mut line = |from: &mut dyn BufRead| -> Result<String, u16> {
        let mut bytes = Vec::new();
        let n = from.take((MAX_HEAD - head + 1) as u64).read_until(b'\n', &mut bytes).map_err(|_| 400u16)?;
        head += n;
        if head > MAX_HEAD {
            return Err(431);
        }
        if n == 0 {
            return Err(400);
        }
        let text = String::from_utf8(bytes).map_err(|_| 400u16)?;
        Ok(text.trim_end_matches(['\r', '\n']).to_string())
    };
    let first = line(from)?;
    let mut parts = first.split(' ');
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(400);
    };
    if !version.starts_with("HTTP/1.") || !target.starts_with('/') {
        return Err(400);
    }
    let mut headers = Vec::new();
    loop {
        let header = line(from)?;
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':').ok_or(400u16)?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }
    let mut request = Request { method: method.into(), target: target.into(), headers, body: Vec::new() };
    if request.header("transfer-encoding").is_some() {
        return Err(400);
    }
    let length = match request.header("content-length") {
        Some(n) => n.parse::<usize>().map_err(|_| 400u16)?,
        None => 0,
    };
    if length > most(&request) {
        return Err(413);
    }
    request.body = vec![0; length];
    from.read_exact(&mut request.body).map_err(|_| 400u16)?;
    Ok(request)
}

/// A JSON reply, the connection closed after it.
pub fn response(status: u16, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        reason(status),
        body.len()
    )
    .into_bytes()
}

/// The phone's page, or its script: never cached, never framed, nothing loaded from elsewhere, and
/// no `Referer` (the URL holds the token) on a link it opens.
pub fn page(kind: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: {CSP}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// Its own script and fetches alone; styles inline (the one `<style>`); no frame, form or `<base>`.
const CSP: &str = "default-src 'none'; script-src 'self'; connect-src 'self'; style-src 'unsafe-inline'; \
                   img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// `{"error": "..."}` with its status.
pub fn error(status: u16) -> Vec<u8> {
    response(status, &serde_json::json!({ "error": reason(status) }).to_string())
}

pub fn reason(status: u16) -> &'static str {
    match status {
        101 => "Switching Protocols",
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Content",
        426 => "Upgrade Required",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Request, u16> {
        read(&mut text.as_bytes(), |_| MAX_BODY)
    }

    #[test]
    fn a_request_is_its_line_headers_and_body() {
        let r = parse("POST /v1/t/x HTTP/1.1\r\nHost: h\r\nContent-Length: 2\r\n\r\n{}").unwrap();
        assert_eq!((r.method.as_str(), r.target.as_str(), r.body.as_slice()), ("POST", "/v1/t/x", &b"{}"[..]));
        assert_eq!(r.header("host"), Some("h"));
        assert_eq!(parse("GET /x HTTP/1.1\n\n").unwrap().body, b"");
    }

    #[test]
    fn a_wrong_or_too_large_request_is_refused() {
        assert_eq!(parse("GET\r\n\r\n"), Err(400));
        assert_eq!(parse("GET x HTTP/1.1\r\n\r\n"), Err(400));
        assert_eq!(parse("GET /x HTTP/1.1\r\nbad\r\n\r\n"), Err(400));
        assert_eq!(parse("GET /x HTTP/1.1\r\nContent-Length: 5\r\n\r\n{}"), Err(400));
        assert_eq!(parse("GET /x HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n"), Err(400));
        assert_eq!(parse(&format!("GET /x HTTP/1.1\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1)), Err(413));
        // A larger limit by its path: the body is read whole.
        let big = format!("POST /big HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}", MAX_BODY + 1, "a".repeat(MAX_BODY + 1));
        let most = |r: &Request| if r.target == "/big" { 2 * MAX_BODY } else { MAX_BODY };
        assert_eq!(read(&mut big.as_bytes(), most).map(|r| r.body.len()), Ok(MAX_BODY + 1));
        assert_eq!(parse(&format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(MAX_HEAD))), Err(431));
    }

    #[test]
    fn a_reply_says_its_length_and_closes() {
        let text = String::from_utf8(response(200, "{}")).unwrap();
        assert!(text.starts_with("HTTP/1.1 200 OK\r\n"), "{text}");
        assert!(text.contains("Content-Length: 2\r\n") && text.contains("Connection: close\r\n"));
        assert!(text.ends_with("\r\n\r\n{}"));
    }
}
