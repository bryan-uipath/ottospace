//! What ottospace's own log (`<home>/log`) is told of apps: what ottospace saw of one (`Said::Fetch`, `Permission`,
//! `Store`, `NotReady`), and what its page says of itself (`Failure`, `Entry`). Names, numbers and ids alone: a page's
//! words, an error's text and an address go no further than here. Few lines an hour for each app, the rest counted.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::Refused;
use super::grants::Line;

/// For each app and event: this many lines, then none until the hour is over.
const LINES: usize = 20;
const HOUR: u64 = 3_600_000;
/// The most names and keys one app may use in all: more are made up from what it holds.
const WORDS: usize = 32;
const MAX_WORD: usize = 32;
/// Of one `taloplex.log`: its keys, and its JSON's bytes.
const MAX_FIELDS: usize = 8;
const MAX_ENTRY: usize = 1024;
/// An answer this late is slow.
pub const SLOW_MS: u64 = 5_000;
/// An app that shows this long and has not said it drew.
pub const READY_MS: u64 = 10_000;
/// An error's text, and an app's file of them, in bytes.
const MAX_TEXT: usize = 6_000;
pub const MAX_FILE: usize = 64 << 10;
/// That file, beside what the app keeps.
pub const FILE: &str = "errors.txt";

/// The app a line is about. Its id may be the user's words (`wheel-that-picks-who`): `app` is a hash of it, the same
/// each night.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Who {
    pub app: String,
    /// Its draft in Design, not the app as kept.
    pub draft: bool,
    /// A repository's.
    pub repo: bool,
}

/// An error in a page, as the page says it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Failure {
    kind: Kind,
    /// The error's class; any but JavaScript's own is `other` in the log.
    #[serde(default)]
    name: String,
    /// A refusal of ottospace's nobody caught (`Refused::code`).
    #[serde(default)]
    code: Option<String>,
    /// Where in its file; 0: not known.
    #[serde(default)]
    line: u32,
    #[serde(default)]
    col: u32,
    /// How many this stands for: a page in a loop holds them back.
    #[serde(default)]
    times: u32,
    /// Others it could not hold, told of by their number alone.
    #[serde(default)]
    lost: u32,
    /// Its message and stack: content, for its own file alone.
    #[serde(default)]
    text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Error,
    Rejection,
    /// A part of the page did not load.
    Load,
    /// Its policy refused one.
    Refused,
}

impl Failure {
    pub(super) fn read(value: &str) -> Result<Self, Refused> {
        let mut read: Self = serde_json::from_str(value).map_err(|_| Refused::BadInput)?;
        read.text.truncate(read.text.floor_char_boundary(MAX_TEXT));
        read.times = read.times.max(1);
        Ok(read)
    }

    fn class(&self) -> &'static str {
        const OWN: [&str; 9] = [
            "Error",
            "TypeError",
            "ReferenceError",
            "RangeError",
            "SyntaxError",
            "URIError",
            "EvalError",
            "AggregateError",
            "SecurityError",
        ];
        OWN.iter().find(|own| **own == self.name).copied().unwrap_or("other")
    }

    fn refusal(&self) -> Option<&'static str> {
        self.code.as_deref().and_then(Refused::of).map(Refused::code)
    }

    /// The app's file of errors with this one first, the oldest gone past `MAX_FILE`. Its text is indented: none of it
    /// reads as another entry.
    pub fn kept(&self, before: &str, at: &str, draft: bool) -> String {
        let (kind, class) = (json!(self.kind), self.class());
        let kind = kind.as_str().unwrap_or_default();
        let place = if self.line > 0 { format!(", line {}:{}", self.line, self.col) } else { String::new() };
        let of = if draft { " (draft)" } else { "" };
        let mut text = format!("{at} {kind} {class}{place}{of}\n");
        for line in self.text.lines() {
            let line: String = line.chars().filter(|c| !c.is_control() || *c == '\t').collect();
            if !line.trim().is_empty() {
                text.push_str(&format!("  {line}\n"));
            }
        }
        text.push('\n');
        text.push_str(before);
        if text.len() > MAX_FILE {
            // To the end of a whole entry.
            let most = &text[..text.floor_char_boundary(MAX_FILE)];
            text.truncate(most.rfind("\n\n").map_or(0, |at| at + 2));
        }
        text
    }
}

/// `taloplex.log(name, fields)`: numbers, yes and no.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    name: String,
    fields: Map<String, Value>,
}

impl Entry {
    /// `value`: the fields' JSON. One word or value of another kind refuses it whole, told as any call's.
    pub(super) fn read(name: &str, value: &str) -> Result<Self, Refused> {
        if value.len() > MAX_ENTRY {
            return Err(Refused::TooBig);
        }
        let Ok(Value::Object(fields)) = serde_json::from_str(value) else { return Err(Refused::BadInput) };
        let plain = |(key, value): (&String, &Value)| is_word(key) && (value.is_number() || value.is_boolean());
        if !is_word(name) || fields.len() > MAX_FIELDS || !fields.iter().all(plain) {
            return Err(Refused::BadInput);
        }
        Ok(Self { name: name.into(), fields })
    }
}

/// e.g. `refresh`, `cache_hits`.
fn is_word(word: &str) -> bool {
    let plain = word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    plain && word.len() <= MAX_WORD && word.starts_with(|c: char| c.is_ascii_lowercase())
}

/// What became of a line of `uses`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Did {
    Asked,
    Allowed,
    Refused,
    /// The card's ×: not now, no answer.
    Later,
    /// The user's answer, yes or no.
    TakenBack,
}

/// One thing said of an app.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Error(Failure),
    Entry(Entry),
    /// Failed, refused or slow. `host`: one its app.json lists; another is the page's words.
    Fetch {
        host: Option<String>,
        gh: bool,
        came: Result<u16, Refused>,
        ms: u64,
        bytes: usize,
    },
    /// A page not opened. `host`: as in `Fetch`.
    Open {
        host: Option<String>,
        code: Refused,
    },
    Permission {
        line: Line,
        did: Did,
    },
    Store {
        /// `get` or `set`.
        op: &'static str,
        code: Refused,
    },
    NotReady {
        ms: u64,
    },
}

impl Said {
    /// A request that is over. None: nothing to tell.
    pub fn fetch(host: Option<String>, gh: bool, came: Result<u16, Refused>, ms: u64, bytes: usize) -> Option<Self> {
        let fine = came.is_ok_and(|status| status < 400) && ms < SLOW_MS;
        (!fine).then_some(Said::Fetch { host, gh, came, ms, bytes })
    }

    /// A `get`, `set`, `fetch` or `open` (`op`) refused as it was read, or in the page: its host is then the page's words.
    pub fn refused(op: &str, code: Refused) -> Option<Self> {
        match op {
            "fetch" => Self::fetch(None, false, Err(code), 0, 0),
            "open" => Some(Said::Open { host: None, code }),
            "get" => Some(Said::Store { op: "get", code }),
            "set" => Some(Said::Store { op: "set", code }),
            _ => None,
        }
    }

    fn event(&self) -> &'static str {
        match self {
            Said::Error(_) => "app_error",
            Said::Entry(_) => "app_log",
            Said::Fetch { .. } => "app_fetch",
            Said::Open { .. } => "app_open",
            Said::Permission { .. } => "app_permission",
            Said::Store { .. } => "app_store",
            Said::NotReady { .. } => "app_not_ready",
        }
    }

    /// Its fields, and what makes another the same again (none: each is its own).
    fn told(&self) -> (Value, Option<String>) {
        match self {
            Said::Error(of) => {
                let (kind, class, code) = (of.kind, of.class(), of.refusal());
                let fields = json!({ "kind": kind, "class": class, "code": code, "line": of.line, "col": of.col });
                let key = fields.to_string();
                (fields, Some(key))
            }
            Said::Entry(of) => (json!({ "name": of.name, "fields": of.fields }), None),
            Said::Fetch { host, gh, came, ms, bytes } => {
                let (status, code) = (came.ok(), came.err().map(Refused::code));
                let key = json!([host, gh, status, code]).to_string();
                let fields =
                    json!({ "host": host, "gh": gh, "status": status, "code": code, "ms": ms, "bytes": bytes });
                (fields, Some(key))
            }
            Said::Open { host, code } => {
                let fields = json!({ "host": host, "code": code.code() });
                let key = fields.to_string();
                (fields, Some(key))
            }
            Said::Permission { line, did } => {
                let (access, gh) = (line.access, line.login.is_some());
                (json!({ "host": line.host, "access": access, "gh": gh, "did": did }), None)
            }
            Said::Store { op, code } => {
                (json!({ "op": op, "code": code.code() }), Some(format!("{op} {}", code.code())))
            }
            Said::NotReady { ms } => (json!({ "ms": ms }), Some(String::new())),
        }
    }
}

/// An event's name and fields, for the log.
pub type Told = (&'static str, Value);

/// One app's lines of one event, in an hour.
#[derive(Debug, Default)]
struct Hour {
    since: u64,
    lines: usize,
    dropped: u64,
    /// Each that may come again: its fields as first told, and how many came.
    again: BTreeMap<String, (Value, u64)>,
    /// The texts of errors kept: two of one place and class may say different things.
    texts: BTreeSet<String>,
}

/// What was told of each app lately: the limits.
#[derive(Debug, Default)]
pub struct Log {
    hours: BTreeMap<(Who, &'static str), Hour>,
    words: BTreeMap<Who, BTreeSet<String>>,
}

impl Log {
    /// `who` says, or is seen to do, `said` at `now` (ms): its line, if it is one to write now, and whether an error's
    /// text is one to keep.
    pub fn hear(&mut self, who: &Who, said: &Said, now: u64) -> (Option<Told>, bool) {
        let event = said.event();
        let known = self.knows(who, said);
        let hour = self.hours.entry((who.clone(), event)).or_insert_with(|| Hour { since: now, ..Default::default() });
        let (mut times, mut keep) = (1, false);
        if let Said::Error(of) = said {
            times = u64::from(of.times);
            hour.dropped += u64::from(of.lost);
            keep = hour.texts.len() < LINES && hour.texts.insert(of.text.clone());
        }
        // The user's answers are theirs to make: no asking of the app's keeps one out.
        let capped = !matches!(said, Said::Permission { did, .. } if *did != Did::Asked);
        let (fields, key) = said.told();
        if let Some((_, n)) = key.as_ref().and_then(|key| hour.again.get_mut(key)) {
            *n += times;
            return (None, keep);
        }
        if capped && hour.lines >= LINES || !known {
            hour.dropped += times;
            return (None, keep);
        }
        hour.lines += usize::from(capped);
        if let Some(key) = key {
            hour.again.insert(key, (fields.clone(), times));
        }
        (Some((event, about(who, fields))), keep)
    }

    /// The hours that are over (`all`: every one, as ottospace quits): how often each came in all, and what was dropped.
    pub fn over(&mut self, now: u64, all: bool) -> Vec<Told> {
        let mut lines = Vec::new();
        // A clock set back ends one too.
        self.hours.retain(|(who, event), hour| {
            let over = all || now < hour.since || now - hour.since >= HOUR;
            if over {
                for (fields, n) in hour.again.values().filter(|(_, n)| *n > 1) {
                    let mut fields = fields.clone();
                    fields["n"] = json!(n);
                    lines.push((*event, about(who, fields)));
                }
                if hour.dropped > 0 {
                    lines.push(("app_dropped", about(who, json!({ "of": event, "dropped": hour.dropped }))));
                }
            }
            !over
        });
        lines
    }

    /// Whether an entry's words are among the app's few.
    fn knows(&mut self, who: &Who, said: &Said) -> bool {
        let Said::Entry(of) = said else { return true };
        let words = self.words.entry(who.clone()).or_default();
        let new: BTreeSet<String> =
            of.fields.keys().chain([&of.name]).filter(|word| !words.contains(*word)).cloned().collect();
        let fits = words.len() + new.len() <= WORDS;
        if fits {
            words.extend(new);
        }
        fits
    }
}

fn about(who: &Who, mut fields: Value) -> Value {
    fields["app"] = json!(who.app);
    fields["draft"] = json!(who.draft);
    fields["repo"] = json!(who.repo);
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::applets::{Call, ask};

    fn who() -> Who {
        Who { app: "1a2b3c4d".into(), draft: false, repo: false }
    }

    /// `value` as text, its keys in order: a build of the whole workspace keeps them as written (`preserve_order`).
    fn sorted(value: &Value) -> String {
        let Value::Object(map) = value else { return value.to_string() };
        let keys: std::collections::BTreeMap<_, _> = map.iter().map(|(key, value)| (key, sorted(value))).collect();
        let said: Vec<String> = keys.iter().map(|(key, value)| format!("{key:?}:{value}")).collect();
        format!("{{{}}}", said.join(","))
    }

    /// What a page's line comes to in the log, as text.
    fn logged(line: Value) -> Result<String, Refused> {
        let mut line = line;
        (line["token"], line["id"]) = (json!("0123456789abcdef"), json!(1));
        let said = match ask(&line.to_string()).unwrap().call? {
            Call::Error(of) => Said::Error(of),
            Call::Log(of) => Said::Entry(of),
            call => panic!("{call:?}"),
        };
        Ok(Log::default()
            .hear(&who(), &said, 0)
            .0
            .iter()
            .map(|(event, fields)| format!("{event} {}", sorted(fields)))
            .collect())
    }

    fn log(name: &str, fields: &str) -> Result<String, Refused> {
        logged(json!({ "op": "log", "key": name, "value": fields }))
    }

    fn failure(name: &str, line: u32, text: &str) -> Failure {
        let value = json!({ "kind": "error", "name": name, "line": line, "col": 4, "text": text });
        Failure::read(&value.to_string()).unwrap()
    }

    #[test]
    fn an_app_logs_a_word_with_numbers_and_yes_or_no_alone() {
        let line = log("refresh", r#"{"ms":5200,"prs":387,"full":true}"#).unwrap();
        let want = r#"app_log {"app":"1a2b3c4d","draft":false,"fields":{"full":true,"ms":5200,"prs":387},"name":"refresh","repo":false}"#;
        assert_eq!(line, want);
        assert!(log("opened", "{}").is_ok());
        let nine = r#"{"a":1,"b":1,"c":1,"d":1,"e":1,"f":1,"g":1,"h":1,"i":1}"#;
        let bad = [
            ("refresh", r#"{"title":"Fix the merger"}"#),
            ("refresh", r#"{"a":["Fix the merger"]}"#),
            ("refresh", r#"{"a":{"b":1}}"#),
            ("refresh", r#"{"a":null}"#),
            ("refresh", r#"{"Fix the merger":1}"#),
            ("refresh", r#"{"":1}"#),
            ("refresh", r#"["a"]"#),
            ("refresh", "1"),
            ("refresh", ""),
            ("refresh", nine),
            ("Fix the merger", "{}"),
            ("fix-the-merger", "{}"),
            ("1st", "{}"),
            ("é", "{}"),
            (&"a".repeat(33), "{}"),
        ];
        for (name, fields) in bad {
            assert_eq!(log(name, fields), Err(Refused::BadInput), "{name} {fields}");
        }
        assert_eq!(log("a", &format!(r#"{{"a":1{}}}"#, " ".repeat(2000))), Err(Refused::TooBig));
        assert_eq!(logged(json!({ "op": "log", "value": "{}" })), Err(Refused::BadInput), "no name");
    }

    /// The words of an entry are its own fields' (`fields`, `name`): none stands where ottospace's are.
    #[test]
    fn an_app_cannot_pose_as_another_or_as_ottospace() {
        let line = log("app_permission", r#"{"app":7,"draft":true,"repo":true,"ev":1,"at":2}"#).unwrap();
        assert!(line.starts_with(r#"app_log {"app":"1a2b3c4d","draft":false,"#), "{line}");
        let own = json!({ "op": "error", "app": "other", "ev": "panic", "value":
            r#"{"kind":"error","app":"other","ev":"panic","draft":true,"n":9}"# });
        let line = logged(own).unwrap();
        assert!(line.starts_with(r#"app_error {"app":"1a2b3c4d","#), "{line}");
        assert!(
            !line.contains("other\",\"draft") && !line.contains("panic") && line.contains(r#""draft":false"#),
            "{line}"
        );
        assert_eq!(logged(json!({ "op": "error", "value": r#"{"kind":"panic"}"# })), Err(Refused::BadInput));
    }

    #[test]
    fn an_errors_words_stay_out_of_the_log() {
        let value = json!({ "kind": "rejection", "name": "Fix the merger", "code": "Fix the merger", "line": 12, "col": 4,
            "text": "Fix the merger\n at https://a.example.com/?token=made-up" });
        let line = logged(json!({ "op": "error", "value": value.to_string() })).unwrap();
        let want = r#"app_error {"app":"1a2b3c4d","class":"other","code":null,"col":4,"draft":false,"kind":"rejection","line":12,"repo":false}"#;
        assert_eq!(line, want);
        let value = json!({ "kind": "rejection", "name": "Error", "code": "not_approved" });
        let line = logged(json!({ "op": "error", "value": value.to_string() })).unwrap();
        assert!(line.contains(r#""class":"Error","code":"not_approved""#), "{line}");
    }

    /// What a page says it was refused is its script's own two: never what ottospace alone sees.
    #[test]
    fn a_page_cannot_say_what_ottospace_saw() {
        let of = |code: &str| {
            ask(&json!({ "token": "0123456789abcdef", "id": 1, "op": "unsent", "key": "fetch", "value": code })
                .to_string())
        };
        let call = |code| of(code).unwrap().call;
        assert!(call("bad_input").is_ok() && call("too_big").is_ok());
        assert!(["not_approved", "unavailable", "busy"].iter().all(|code| call(code) == Err(Refused::BadInput)));
    }

    #[test]
    fn a_request_is_told_failed_refused_or_slow() {
        let of = |came, ms| Said::fetch(Some("a.example.com".into()), false, came, ms, 10);
        assert_eq!((of(Ok(200), 40), of(Ok(302), SLOW_MS - 1)), (None, None));
        assert!(of(Ok(200), SLOW_MS).is_some() && of(Ok(404), 1).is_some() && of(Err(Refused::TooBig), 1).is_some());
        let told = Log::default().hear(&who(), &of(Ok(502), 90).unwrap(), 0).0;
        let want = json!({ "app": "1a2b3c4d", "draft": false, "repo": false, "host": "a.example.com", "gh": false,
            "status": 502, "code": null, "ms": 90, "bytes": 10 });
        assert_eq!(told, Some(("app_fetch", want)));
    }

    #[test]
    fn one_that_comes_again_is_counted_once_the_hour_is_over() {
        let (mut log, who) = (Log::default(), who());
        let said = Said::Error(failure("TypeError", 3, "a"));
        assert_eq!(log.hear(&who, &said, 0).0.unwrap().0, "app_error");
        // Another text at the same place is the same error to the log, and one more of the few kept.
        let mut kept = 1;
        for at in 1..500 {
            let (line, keep) = log.hear(&who, &Said::Error(failure("TypeError", 3, &format!("pr {at}"))), at);
            assert_eq!(line, None);
            kept += usize::from(keep);
        }
        assert_eq!((kept, log.hear(&who, &said, 500)), (LINES, (None, false)));
        assert!(log.over(HOUR - 1, false).is_empty());
        let told = log.over(HOUR, false);
        assert_eq!((told.len(), told[0].0, &told[0].1["n"]), (1, "app_error", &json!(501)));
        assert!(log.over(HOUR, true).is_empty(), "told once");
        assert!(log.hear(&who, &said, HOUR).0.is_some(), "told again in the next hour");
        // A clock set back does not hold it for ever.
        log.over(5, false);
        assert!(log.hear(&who, &said, 5).0.is_some());
        // A page's own count of those it held back, and of those it could not.
        let many = Failure::read(r#"{"kind":"error","times":40,"lost":7}"#).unwrap();
        log.hear(&who, &Said::Error(many), 6);
        let told = log.over(6, true);
        assert!(told.iter().any(|(_, fields)| fields["n"] == 40), "{told:?}");
        assert!(told.iter().any(|(event, fields)| *event == "app_dropped" && fields["dropped"] == 7), "{told:?}");
    }

    #[test]
    fn a_flood_is_a_few_lines_and_a_count_and_hides_nothing_ottospace_saw() {
        let (mut log, who) = (Log::default(), who());
        let entry = Entry::read("tick", r#"{"n":1}"#).unwrap();
        let mut lines = 0;
        for at in 0..100_000 {
            lines += usize::from(log.hear(&who, &Said::Entry(entry.clone()), at / 100).0.is_some());
            let error = Said::Error(failure("Error", at as u32 + 1, ""));
            lines += usize::from(log.hear(&who, &error, at / 100).0.is_some());
        }
        assert_eq!(lines, 2 * LINES);
        let fetch = Said::fetch(None, false, Err(Refused::NotApproved), 0, 0).unwrap();
        assert!(log.hear(&who, &fetch, 1_000).0.is_some());
        assert!(
            log.hear(&Who { draft: true, ..who.clone() }, &Said::Entry(entry.clone()), 1_000).0.is_some(),
            "its draft apart"
        );
        assert!(
            log.hear(&Who { app: "2".into(), ..who.clone() }, &Said::Entry(entry), 1_000).0.is_some(),
            "another app's"
        );
        let told = log.over(1_000, true);
        let dropped: Vec<_> = told.iter().filter(|(event, _)| *event == "app_dropped").map(|(_, f)| f).collect();
        assert_eq!(dropped.len(), 2);
        assert!(dropped.iter().all(|f| f["dropped"] == 100_000 - LINES), "{dropped:?}");
    }

    /// Words made up as it goes (a title in pieces) run out.
    #[test]
    fn an_app_has_few_words() {
        let (mut log, who) = (Log::default(), who());
        let said = |n: usize| Said::Entry(Entry::read(&format!("w{n}"), "{}").unwrap());
        // An hour each: the lines are not what runs out.
        let told = |log: &mut Log, who: &Who, n: usize, at: usize| {
            log.over(at as u64 * HOUR, false);
            log.hear(who, &said(n), at as u64 * HOUR).0.is_some()
        };
        assert!((0..WORDS).all(|n| told(&mut log, &who, n, n)));
        assert!(!told(&mut log, &who, WORDS, WORDS) && told(&mut log, &who, 0, WORDS + 1));
        assert!(told(&mut log, &Who { draft: true, ..who.clone() }, WORDS, WORDS), "a draft's are its own");
    }

    /// An app that asks for all it lists leaves room for what the user answers.
    #[test]
    fn the_users_answers_are_always_told() {
        let (mut log, who) = (Log::default(), who());
        let line = Line { host: "a.example.com".into(), login: None, access: super::super::grants::Access::Read };
        let said = |did| Said::Permission { line: line.clone(), did };
        let told = |log: &mut Log, did| (0..30).filter(|_| log.hear(&who, &said(did), 0).0.is_some()).count();
        assert_eq!(told(&mut log, Did::Asked), LINES);
        assert_eq!([Did::Allowed, Did::Refused, Did::Later, Did::TakenBack].map(|did| told(&mut log, did)), [30; 4]);
    }

    #[test]
    fn an_apps_errors_are_kept_whole_and_the_oldest_go() {
        let of = failure("TypeError", 12, "Fix the \u{1b}[31mmerger\n\n2026 error Error\n  at spin");
        let text = of.kept("", "2026-12-30T06:00:00-08:00", true);
        let want = "2026-12-30T06:00:00-08:00 error TypeError, line 12:4 (draft)\n  Fix the [31mmerger\n  2026 error Error\n    at spin\n\n";
        assert_eq!(text, want);
        let long = failure("Error", 0, &"é".repeat(MAX_TEXT));
        let mut text = String::new();
        for n in 0..40 {
            text = long.kept(&text, &format!("at-{n}"), false);
            assert!(text.len() <= MAX_FILE && text.starts_with(&format!("at-{n} ")) && text.ends_with("é\n\n"));
        }
        assert!(text.contains("at-39 error Error\n") && !text.contains("at-0 "));
    }
}
