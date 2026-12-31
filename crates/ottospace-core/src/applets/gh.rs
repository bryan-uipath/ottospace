//! An app's request to GitHub by the user's `gh` (`uses`: `"login": "gh"`): what is asked of it, and whether that
//! only reads. ottospace holds no token; `gh` adds it, to `HOST` alone.

use serde::Deserialize;

use super::Refused;
use super::fetch::{Method, Request};
use super::graphql::{self, Refusal};

/// The one host the login is for.
pub const HOST: &str = "api.github.com";

/// The headers a page may set here: GitHub's version and form of the answer, no more.
const HEADERS: [&str; 4] = ["accept", "content-type", "if-none-match", "x-github-api-version"];

/// A request as `gh` is given it: its arguments, and what goes on its standard input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub args: Vec<String>,
    pub body: Option<String>,
    /// It is more than a read: the line must be `write`.
    pub writes: bool,
}

/// `request`, its address parsed to `url` (`https://api.github.com/…`), for `gh api`. A read is `GET` and `HEAD`, and
/// a `POST` to `/graphql` of queries alone.
pub fn asked(request: &Request, url: &str) -> Result<Asked, Refused> {
    let at = url.strip_prefix("https://").and_then(|url| url.strip_prefix(HOST)).filter(|at| at.starts_with('/'));
    // `{owner}` is gh's to fill in, from a repository.
    let at = at.filter(|at| !at.contains(['{', '}'])).ok_or(Refused::BadInput)?;
    let known = |(name, _): &(String, String)| HEADERS.contains(&name.to_ascii_lowercase().as_str());
    if !request.headers.iter().all(known) {
        return Err(Refused::BadInput);
    }
    let graph = at == "/graphql" && request.method == Method::Post;
    // Any other way to it (a query in the address, `//graphql`, `/%67raphql`) is no way in.
    if !graph && is_graphql(at) {
        return Err(Refused::BadInput);
    }
    let (body, writes) = match (&request.body, graph) {
        (Some(body), true) => document(body)?,
        (None, true) => return Err(Refused::BadInput),
        (body, false) => (body.clone(), !request.method.reads()),
    };
    // gh takes what holds `://` for a whole address, and fills in `:owner` as it does `{owner}`.
    let path = if graph { "graphql".into() } else { at.replace(':', "%3A") };
    // `--include`: its status, which gh says nowhere else.
    let mut args: Vec<String> =
        ["api", "--hostname", "github.com", "--include", "--method", request.method.name()].map(String::from).into();
    // A document's type is gh's to say, JSON: read as a form, its strings could hold another document.
    let sent = request.headers.iter().filter(|(name, _)| !(graph && name.eq_ignore_ascii_case("content-type")));
    args.extend(sent.flat_map(|(name, value)| ["-H".into(), format!("{name}: {value}")]));
    if body.is_some() {
        args.extend(["--input", "-"].map(String::from));
    }
    args.extend(["--".into(), path]);
    Ok(Asked { args, body, writes })
}

/// Whether `at` (a path and its query) leads to GraphQL, however it is written. A repository or folder may be named so.
fn is_graphql(at: &str) -> bool {
    let mut path = at.split(['?', '#']).next().unwrap_or_default().to_string();
    // Coded more than once too.
    for _ in 0..4 {
        // No text once decoded: nothing of GitHub's is.
        let Some(plain) = crate::links::decode(&path) else { return true };
        if plain == path {
            break;
        }
        path = plain;
    }
    let parts: Vec<&str> = path.split('/').map(str::trim).filter(|part| !part.is_empty() && *part != ".").collect();
    parts.contains(&"..") || matches!(parts[..], [only] if only.eq_ignore_ascii_case("graphql"))
}

/// GraphQL's body, written anew, and whether it does more than read.
fn document(body: &str) -> Result<(Option<String>, bool), Refused> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Body {
        query: String,
        variables: Option<serde_json::Map<String, serde_json::Value>>,
        #[serde(rename = "operationName")]
        name: Option<String>,
    }
    let Body { query, variables, name } = serde_json::from_str(body).map_err(|_| Refused::BadInput)?;
    let (query, writes) = match graphql::reads(&query) {
        Ok(read) => (read, false),
        Err(Refusal::Writes) => (query, true),
        Err(Refusal::Unreadable) => return Err(Refused::BadInput),
    };
    let mut anew = serde_json::json!({ "query": query, "variables": variables.unwrap_or_default() });
    if let Some(name) = name {
        anew["operationName"] = name.into();
    }
    let anew = anew.to_string();
    // Written anew it is longer: a space between its words.
    if anew.len() > super::MAX_VALUE { Err(Refused::TooBig) } else { Ok((Some(anew), writes)) }
}

/// What `gh api --include` said: the status, and the body. None: it reached nobody.
pub fn answered(out: &str) -> Option<(u16, &str)> {
    let status = out.strip_prefix("HTTP/")?.split_whitespace().nth(1)?.parse().ok()?;
    let body = [out.find("\r\n\r\n").map(|at| at + 4), out.find("\n\n").map(|at| at + 2)];
    Some((status, &out[body.into_iter().flatten().min()?..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(method: Method, at: &str, body: Option<&str>) -> Result<Asked, Refused> {
        let url = format!("https://api.github.com{at}");
        let request = Request { url: url.clone(), method, headers: vec![], body: body.map(String::from) };
        asked(&request, &url)
    }

    fn graph(query: &str) -> Result<Asked, Refused> {
        of(Method::Post, "/graphql", Some(&serde_json::json!({ "query": query }).to_string()))
    }

    #[test]
    fn a_read_goes_to_gh_as_fixed_arguments_and_its_words_on_standard_input() {
        let read = of(Method::Get, "/search/issues?q=is:pr&u=https://a", None).unwrap();
        let args = "api --hostname github.com --include --method GET -- /search/issues?q=is%3Apr&u=https%3A//a";
        assert_eq!((read.args.join(" ").as_str(), read.body, read.writes), (args, None, false));
        let read = graph("query A { viewer { login } } # mutation").unwrap();
        assert_eq!(read.args.join(" "), "api --hostname github.com --include --method POST --input - -- graphql");
        assert_eq!(read.body.unwrap(), r#"{"query":"query A { viewer { login } }","variables":{}}"#);
        assert!(!read.writes);
        for at in ["/repos/graphql/graphql-js", "/repos/a/graphql", "/repos/a/b/labels/100%25"] {
            assert_eq!(of(Method::Get, at, None).unwrap().args.last().unwrap(), at);
        }
        let none = of(Method::Post, "/graphql", Some(r#"{"query":"{ a }","variables":null}"#)).unwrap();
        assert_eq!(none.body.unwrap(), r#"{"query":"{ a }","variables":{}}"#);
        assert_eq!(graph(&format!("{{{}}}", "a{b}".repeat(200_000))), Err(Refused::TooBig));
        assert!(of(Method::Put, "/repos/a/b/pulls/1/merge", Some("{}")).unwrap().writes);
        assert!(of(Method::Post, "/repos/a/b/issues", Some("{}")).unwrap().writes);
    }

    #[test]
    fn a_mutation_is_a_write_however_it_is_sent() {
        for query in ["mutation { a }", "query Safe { a } mutation B { b }", "fragment F on A { b } mutation { ...F }"]
        {
            assert!(graph(query).unwrap().writes, "{query}");
        }
        let named = r#"{"query":"query Safe { a } mutation B { b }","operationName":"Safe"}"#;
        assert!(of(Method::Post, "/graphql", Some(named)).unwrap().writes);
        for body in [
            r#"{"query":"{ a }","query":"mutation { a }"}"#,
            r#"[{"query":"mutation { a }"}]"#,
            r#"{"query":"{ a }","extensions":{"persistedQuery":{}}}"#,
            r#"{"query":"{ a"}"#,
            r#"{"id":"1"}"#,
            "query=mutation",
        ] {
            assert_eq!(of(Method::Post, "/graphql", Some(body)), Err(Refused::BadInput), "{body}");
        }
        assert_eq!(of(Method::Post, "/graphql", None), Err(Refused::BadInput));
        for at in [
            "/graphql?query=mutation",
            "/graphql/",
            "//graphql",
            "/%67raphql",
            "/GraphQL",
            "/%2567raphql",
            "/x/%2e%2e/graphql",
            "/%252e/graphql",
        ] {
            for method in [Method::Get, Method::Post] {
                assert_eq!(
                    of(method, at, method.reads().then_some(()).map_or(Some("{}"), |()| None)),
                    Err(Refused::BadInput),
                    "{at}"
                );
            }
        }
    }

    #[test]
    fn a_page_names_no_other_type_for_a_document() {
        let headers = [("Content-type", "application/x-www-form-urlencoded"), ("Accept", "a")];
        let headers = headers.map(|(name, value)| (name.to_string(), value.to_string())).to_vec();
        let url = "https://api.github.com/graphql";
        let body = Some(r#"{"query":"{ a(b: \"&query=mutation{c}&\") }"}"#.to_string());
        let asked = asked(&Request { url: url.into(), method: Method::Post, headers, body }, url).unwrap();
        let args = "api --hostname github.com --include --method POST -H Accept: a --input - -- graphql";
        assert_eq!((asked.args.join(" ").as_str(), asked.writes), (args, false));
    }

    #[test]
    fn no_word_of_a_page_is_ghs_own() {
        let filled = of(Method::Get, "/search/issues?q=repo:owner/a", None).unwrap();
        assert_eq!(filled.args.last().unwrap(), "/search/issues?q=repo%3Aowner/a");
        for at in ["/repos/{owner}/{repo}", "/a?b={branch}"] {
            assert_eq!(of(Method::Get, at, None), Err(Refused::BadInput), "{at}");
        }
        let asks = |url: &str, name: &str| {
            let headers = vec![(name.to_string(), "a".to_string())];
            asked(&Request { url: url.into(), method: Method::Get, headers, body: None }, url)
        };
        assert!(asks("https://api.github.com/a", "Accept").is_ok());
        for (url, name) in [
            ("https://api.github.com/a", "Authorization"),
            ("https://api.github.com/a", "X-GitHub-OTP"),
            ("https://api.github.com.evil.example/a", "Accept"),
            ("https://uploads.github.com/a", "Accept"),
            ("https://api.github.com@evil.example/a", "Accept"),
        ] {
            assert_eq!(asks(url, name), Err(Refused::BadInput), "{url} {name}");
        }
    }

    #[test]
    fn an_answer_is_its_status_and_its_body_and_no_header() {
        assert_eq!(answered("HTTP/2.0 200 OK\r\nX-Oauth-Scopes: repo\r\n\r\n{\"a\":1}"), Some((200, "{\"a\":1}")));
        assert_eq!(answered("HTTP/2.0 404 Not Found\nA: b\n\nno\n\nb"), Some((404, "no\n\nb")));
        assert_eq!(answered("HTTP/2.0 204 No Content\nA: b\r\n\r\n"), Some((204, "")));
        for cut in ["", "gh: not logged in", "HTTP/2.0 200 OK\nA: b\r\n"] {
            assert_eq!(answered(cut), None, "{cut:?}");
        }
    }
}
