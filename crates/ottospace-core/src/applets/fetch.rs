//! `taloplex.fetch`: what an app may ask of the network, and the config curl reads for it. Pure: the shell
//! parses the address, looks the host up and runs curl (`docs/ai/apps/api.md`).

use std::net::IpAddr;

use serde::Deserialize;

use super::Refused;

/// One request's time, its answer's largest body, and how many of an app's run at once.
pub const MAX_SECS: u64 = 30;
pub const MAX_ANSWER: u64 = 5 << 20;
pub const AT_ONCE: usize = 4;
const MAX_HEADERS: usize = 32;
const MAX_HEADER: usize = 4096;
const MAX_URL: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    /// By HTTP's word: a `GET` that changes something at its host is not told apart.
    pub fn reads(self) -> bool {
        matches!(self, Method::Get | Method::Head)
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Head => "HEAD",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
        }
    }
}

/// A page's request, its headers looked at; its address is the shell's to parse.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub url: String,
    pub method: Method,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

impl Request {
    pub(super) fn read(text: &str) -> Result<Self, Refused> {
        let asked: Self = serde_json::from_str(text).map_err(|_| Refused::BadInput)?;
        let fits = asked.url.len() <= MAX_URL && asked.headers.len() <= MAX_HEADERS;
        let body = asked.body.is_none() || !asked.method.reads();
        let headers = asked.headers.iter().all(|(name, value)| header(name, value));
        if text.len() > super::MAX_VALUE {
            return Err(Refused::TooBig);
        }
        (fits && body && headers).then_some(asked).ok_or(Refused::BadInput)
    }
}

/// Whether a page may set this header: none that names who asks or where, frames the message, or makes a
/// `GET` another method (`X-HTTP-Method-Override`).
fn header(name: &str, value: &str) -> bool {
    const OURS: &[&str] = &[
        "authorization",
        "cookie",
        "host",
        "content-length",
        "transfer-encoding",
        "connection",
        "keep-alive",
        "expect",
        "te",
        "trailer",
        "upgrade",
    ];
    let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    // `_` too: some servers read `X_HTTP_METHOD` as `X-HTTP-Method`.
    let lower = name.to_ascii_lowercase().replace('_', "-");
    let ours = OURS.contains(&lower.as_str()) || lower.starts_with("proxy-") || lower.contains("method");
    let plain = value.bytes().all(|b| (b' '..=b'~').contains(&b));
    !name.is_empty() && name.bytes().all(token) && !ours && plain && name.len() + value.len() <= MAX_HEADER
}

/// The config `curl --config -` reads, by the feed's rules (`calendar::curl_config`): `https:` only, no redirect,
/// every address checked and pinned. `url` is as parsed, its host `host`; `body` is a file's path: its words are
/// never in here. The status goes to stderr.
pub fn curl_config(asked: &Request, url: &str, host: &str, pins: &[IpAddr], body: Option<&str>) -> String {
    let quoted = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    let mut config = format!(
        "silent\ngloboff\nproto = \"=https\"\nmax-redirs = 0\nmax-filesize = {MAX_ANSWER}\nconnect-timeout = 10\n\
         max-time = {MAX_SECS}\nwrite-out = \"%{{stderr}}%{{http_code}}\"\nurl = {}\n",
        quoted(url)
    );
    let mut set = |key: &str, value: &str| config.push_str(&format!("{key} = {}\n", quoted(value)));
    if let Some(to) = crate::calendar::resolved(host, 443, pins) {
        set("resolve", &to);
    }
    for (name, value) in &asked.headers {
        // `Name:` would take curl's own away; `Name;` sends it empty.
        set("header", &if value.trim().is_empty() { format!("{name};") } else { format!("{name}: {value}") });
    }
    match asked.method {
        Method::Get => {}
        // Its answer is headers alone, which the page is not given.
        Method::Head => {
            config.push_str("head\noutput = \"/dev/null\"\n");
        }
        method => {
            set("request", method.name());
            if !asked.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("content-type")) {
                set("header", "Content-Type: text/plain;charset=UTF-8");
            }
            match body {
                Some(file) => set("data-binary", &format!("@{file}")),
                None => set("data-binary", ""),
            }
        }
    }
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(rest: &str) -> Result<Request, Refused> {
        Request::read(&format!(r#"{{"url":"https://api.example.com/a",{rest}}}"#))
    }

    #[test]
    fn a_request_has_a_known_method_and_no_header_that_is_ours() {
        assert!(read(r#""method":"GET","headers":[["Accept","text/plain"]]"#).is_ok());
        assert!(read(r#""method":"POST","headers":[],"body":"a""#).is_ok());
        for bad in [
            r#""method":"TRACE","headers":[]"#,
            r#""method":"get","headers":[]"#,
            r#""method":"GET","headers":[],"body":"a""#,
            r#""method":"GET","headers":[],"redirect":"follow""#,
            r#""method":"GET","headers":[["Authorization","x"]]"#,
            r#""method":"GET","headers":[["cookie","x"]]"#,
            r#""method":"GET","headers":[["HOST","x"]]"#,
            r#""method":"GET","headers":[["Proxy-Authorization","x"]]"#,
            r#""method":"GET","headers":[["X-HTTP-Method-Override","DELETE"]]"#,
            r#""method":"GET","headers":[["X_HTTP_METHOD","DELETE"]]"#,
            r#""method":"GET","headers":[["A","x\r\nCookie: y"]]"#,
            r#""method":"GET","headers":[["A\nB","x"]]"#,
            r#""method":"GET","headers":[["@/etc/passwd",""]]"#,
            r#""method":"GET","headers":[["","x"]]"#,
        ] {
            assert_eq!(read(bad), Err(Refused::BadInput), "{bad}");
        }
        let long = "a".repeat(crate::applets::MAX_VALUE);
        assert_eq!(read(&format!(r#""method":"POST","headers":[],"body":"{long}""#)), Err(Refused::TooBig));
    }

    #[test]
    fn the_config_follows_no_redirect_pins_every_address_and_escapes_the_pages_words() {
        let asked = read(r#""method":"POST","headers":[["X-A","\"\\"],["X-B",""]],"body":"secret""#).unwrap();
        let pins = ["93.184.216.34".parse().unwrap(), "2606:4700::1".parse().unwrap()];
        let url = "https://api.example.com/a?b=\\";
        let config = curl_config(&asked, url, "api.example.com", &pins, Some("/tmp/body"));
        let has = |line: &str| assert!(config.lines().any(|l| l == line), "{line} in {config}");
        has("proto = \"=https\"");
        has("max-redirs = 0");
        has(r#"url = "https://api.example.com/a?b=\\""#);
        has(r#"resolve = "api.example.com:443:93.184.216.34,[2606:4700::1]""#);
        has(r#"header = "X-A: \"\\""#);
        has(r#"header = "X-B;""#);
        has(r#"data-binary = "@/tmp/body""#);
        assert!(!config.contains("secret") && !config.lines().any(|l| l.starts_with("location")), "{config}");
    }
}
