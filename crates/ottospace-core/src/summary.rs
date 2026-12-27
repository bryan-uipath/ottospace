//! Task summaries (`docs/ai/task-summaries.md`): a cheap model's brief of an idle task, where it
//! is, what is next, what it needs from the user, and links to its pull requests and tickets.
//! The answer is untrusted model text: parsed here, one line a field, capped; a link is a link only
//! if it was in what the summarizer read (`urls`), `https`, on an allowed host, and judged by
//! `links::target`. Pure: the shell runs the summarizer, keeps the file and draws.

use serde::{Deserialize, Serialize};

use crate::links::{self, Target};

/// The longest text field kept; past it, the answer is refused.
pub const TEXT_MAX: usize = 240;
/// The most artifacts kept; the rest are dropped.
pub const ARTIFACTS_MAX: usize = 4;
/// The most choices a suggested reply offers (⌥1–3); the rest are dropped.
pub const CHOICES_MAX: usize = 3;
/// The longest choice kept; past it, the choices are dropped.
pub const CHOICE_MAX: usize = 80;
/// The longest answer read.
pub const ANSWER_MAX: usize = 8 * 1024;
/// The host whose links are always allowed; others only as the settings' `summaries.hosts` say.
pub const GITHUB: &str = "github.com";

/// What an artifact is, as the summarizer said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Pr,
    Issue,
    Ticket,
    Url,
}

/// What the user's click or key on a summary row does (`Action::Brief`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    /// Open it, or fold it.
    Toggle,
    /// Ask again for the reply it read (a failed one too); none while one is on its way.
    Refresh,
    /// As Markdown to the clipboard (`Summary::markdown`).
    Copy,
    /// Its artifact `n`'s link, only a checked one: in a web pane, with `browser` (⌘) the browser.
    Open { n: usize, browser: bool },
    /// Its suggested reply into the empty composer (`suggested_reply`): the free one (`None`, ⇥)
    /// or choice `n` (⌥1–3). Never sent.
    Take(Option<usize>),
    /// Its shelf's piece `n` (`evidence::shelf`), in a pane beside.
    Proof(u32),
    /// Unfold its pieces of older code from their one line, or fold them again.
    OldProof,
}

pub(crate) const USERS_ALONE: &str =
    "only the user opens, copies, asks again for or takes the suggestion of a task's summary";

/// A task's summary row, as drawn: asked or about to be, read, or none coming (a failed answer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row<'a> {
    Pending,
    Ready(&'a Summary),
    Failed,
}

/// A pull request, issue or ticket the task touched. `url`: `None` is drawn as text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub kind: Kind,
    /// Its short name: `#712`, `APP-42`.
    pub label: String,
    pub url: Option<String>,
}

/// A task's summary, checked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub status: String,
    pub next: String,
    pub needs_you: Option<String>,
    pub artifacts: Vec<Artifact>,
    /// A suggested free reply to the agent (`suggested_reply`): one line, no link.
    pub reply: Option<String>,
    /// Up to `CHOICES_MAX` short answers to the agent's question, and which one it recommends.
    pub choices: Vec<String>,
    pub recommended: Option<usize>,
}

/// What a brief suggests the user answer, while their composer is empty (`Model::suggestion`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suggestion<'a> {
    /// Ghost text; ⇥ takes it.
    Reply(&'a str),
    /// Chips, the recommended one lit; ⌥1–3 or a click takes one.
    Choices(&'a [String], Option<usize>),
}

impl Summary {
    /// The summarizer's answer, one JSON object (a code fence round it taken off). `seen`: the URLs
    /// of what it read (`urls`); `hosts`: allowed beside GitHub, lowercase. Refused: not that object,
    /// a field too long, no status.
    pub fn parse(answer: &str, seen: &[String], hosts: &[String]) -> Result<Summary, String> {
        #[derive(Deserialize)]
        struct Said {
            status: String,
            #[serde(default)]
            next: String,
            #[serde(default)]
            needs_you: Option<String>,
            #[serde(default)]
            artifacts: Vec<SaidArtifact>,
            // Lenient: a malformed suggestion drops itself, never the brief.
            #[serde(default)]
            reply: serde_json::Value,
            #[serde(default)]
            choices: serde_json::Value,
            #[serde(default)]
            recommended: serde_json::Value,
        }
        #[derive(Deserialize)]
        struct SaidArtifact {
            kind: Kind,
            #[serde(rename = "ref")]
            label: String,
            #[serde(default)]
            url: Option<String>,
        }
        if answer.len() > ANSWER_MAX {
            return Err("the summary is too long".into());
        }
        let answer = answer.trim();
        let answer = answer.strip_prefix("```json").or_else(|| answer.strip_prefix("```")).unwrap_or(answer);
        let answer = answer.strip_suffix("```").unwrap_or(answer).trim();
        // An object, not an array serde would also read into `Said` by position.
        let value: serde_json::Value = serde_json::from_str(answer).map_err(|_| "the summary does not read")?;
        if !value.is_object() {
            return Err("the summary does not read".into());
        }
        let said: Said = serde_json::from_value(value).map_err(|_| "the summary does not read")?;
        let line = |text: &str| -> Result<String, String> {
            let text = no_links(&crate::spoken::one_line(&crate::transcript::clean(text)));
            if text.chars().count() > TEXT_MAX { Err("the summary is too long".into()) } else { Ok(text) }
        };
        let status = line(&said.status)?;
        if status.is_empty() {
            return Err("the summary has no status".into());
        }
        let needs_you = said.needs_you.as_deref().map(line).transpose()?.filter(|text| !text.is_empty());
        let mut artifacts = Vec::new();
        for a in said.artifacts.into_iter().take(ARTIFACTS_MAX) {
            let url = a.url.filter(|url| link(url, a.kind, seen, hosts));
            // A pull request's link names it: `#712` from the URL, never the model's word for it.
            let pr = url.as_deref().filter(|url| crate::prs::openable(url)).and_then(|url| url.rsplit('/').next());
            let (kind, label) = match pr {
                Some(number) => (Kind::Pr, format!("#{number}")),
                None => (a.kind, line(&a.label)?),
            };
            // No name, nothing to show.
            if !label.is_empty() {
                artifacts.push(Artifact { kind, label, url });
            }
        }
        let reply = said.reply.as_str().and_then(|text| line(text).ok()).filter(|text| !text.is_empty());
        // Each choice one short line; one too long, empty or not text drops them all.
        let choice = |value: &serde_json::Value| {
            let text = line(value.as_str()?).ok()?;
            (!text.is_empty() && text.chars().count() <= CHOICE_MAX).then_some(text)
        };
        let said_choices = said.choices.as_array().map(Vec::as_slice).unwrap_or_default();
        let choices: Option<Vec<String>> = said_choices.iter().take(CHOICES_MAX).map(choice).collect();
        let choices = choices.unwrap_or_default();
        let recommended =
            said.recommended.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| *n < choices.len());
        Ok(Summary { status, next: line(&said.next)?, needs_you, artifacts, reply, choices, recommended })
    }

    /// What it suggests: choices when it has them, else the free reply.
    pub fn suggestion(&self) -> Option<Suggestion<'_>> {
        match (&self.reply, self.choices.is_empty()) {
            (_, false) => Some(Suggestion::Choices(&self.choices, self.recommended)),
            (Some(reply), true) => Some(Suggestion::Reply(reply)),
            (None, true) => None,
        }
    }

    /// Its suggestion dropped (`suggested_reply` off).
    pub fn unsuggested(self) -> Summary {
        Summary { reply: None, choices: Vec::new(), recommended: None, ..self }
    }

    /// The summary as Markdown, for the user to paste: text escaped, checked links as links.
    pub fn markdown(&self, title: &str) -> String {
        let mut out = format!("**{}**\n\n{}", text(title), text(&self.status));
        if !self.next.is_empty() {
            out += &format!("\n\nNext: {}", text(&self.next));
        }
        if let Some(needs) = &self.needs_you {
            out += &format!("\n\nNeeds you: {}", text(needs));
        }
        for artifact in &self.artifacts {
            let label = text(&artifact.label);
            out += &match &artifact.url {
                Some(url) => format!("\n- [{label}]({url})"),
                None => format!("\n- {label}"),
            };
        }
        out
    }
}

/// Whether `url` may be drawn as a link: in what the summarizer read, as written (so neither made
/// up nor carrying the transcript out in its query), `https`, a web link to `links::target`, on
/// GitHub or a host in `hosts`; a pull request's also `prs::openable`.
/// No `&` or `\`: Markdown reads `&amp;` and `\_` in a link, and would open another address.
fn link(url: &str, kind: Kind, seen: &[String], hosts: &[String]) -> bool {
    seen.iter().any(|known| known == url)
        && !url.contains(['&', '\\'])
        && matches!(links::target(url, None), Some(Target::Web(_)))
        && on_hosts(url, hosts)
        && (kind != Kind::Pr || crate::prs::openable(url))
}

/// A bare `#N` pull request's or issue's link in the task's repository `slug` (`prs::slug`), built
/// here, never the model's: `#1010` in `o/r` → `https://github.com/o/r/issues/1010`.
pub(crate) fn repo_link(artifact: &Artifact, slug: &str) -> Option<String> {
    // Digits, no leading zero: the chip's label is the URL's number.
    let number = artifact.label.strip_prefix('#').filter(|n| !n.starts_with('0'))?;
    let number: u32 = number.parse().ok().filter(|_| number.bytes().all(|b| b.is_ascii_digit()))?;
    let path = match artifact.kind {
        Kind::Pr => "pull",
        Kind::Issue => "issues",
        Kind::Ticket | Kind::Url => return None,
    };
    let url = format!("https://github.com/{slug}/{path}/{number}");
    let web = matches!(links::target(&url, None), Some(Target::Web(_)));
    (web && (artifact.kind != Kind::Pr || crate::prs::openable(&url))).then_some(url)
}

/// Whether `url`'s host is GitHub or one in `hosts`: checked again on each use, with the settings
/// of the moment (a host taken out takes its links with it).
pub(crate) fn on_hosts(url: &str, hosts: &[String]) -> bool {
    let host = crate::calendar::host(url).map(str::to_ascii_lowercase);
    host.is_some_and(|host| host == GITHUB || hosts.contains(&host))
}

/// The `https` URLs in `text`, as written, trailing punctuation taken off: what a summary may link.
pub fn urls(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for url in crate::calendar::urls(text) {
        if url.len() > "https://".len() && !found.iter().any(|known| known == url) {
            found.push(url.to_string());
        }
    }
    found
}

/// `text` with each word a reader would link (`https://x`, `www.x`, `a@b.c`) as `(link)`: Markdown
/// and Slack link those by themselves, so only a checked artifact's URL is ever a link.
fn no_links(text: &str) -> String {
    let linked = |word: &str| {
        let word = word.to_ascii_lowercase();
        let scheme = ["http:", "https:"].iter().any(|scheme| word.contains(scheme));
        scheme
            || word.contains("://")
            || word.contains("www.")
            || word.split_once('@').is_some_and(|(_, at)| at.contains('.'))
    };
    let words: Vec<&str> = text.split(' ').map(|word| if linked(word) { "(link)" } else { word }).collect();
    words.join(" ")
}

/// Text for Markdown: a word a reader may link by itself (`main.rs`, `evil.example/x`: Slack links
/// a bare domain) in a code span, which nothing links; any other word escaped.
fn text(text: &str) -> String {
    let linkable = |word: &str| {
        let domain = word
            .char_indices()
            .any(|(at, c)| c == '.' && word[at + 1..].chars().take(2).filter(char::is_ascii_alphabetic).count() == 2);
        domain || word.contains(['/', '@', ':'])
    };
    let word = |word: &str| {
        let core = word.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if linkable(core) { format!("`{}`{}", core.replace('`', ""), &word[core.len()..]) } else { escape(word) }
    };
    text.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

/// `text` with its `&`, `<` and `>` written out: no tag of a prompt's.
pub(crate) fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// `text` fenced as data for the summarizer: `<tag>…</tag>`, its own `&`, `<`, `>` escaped so it
/// cannot close the fence.
pub fn fence(tag: &str, text: &str) -> String {
    let text = escaped(text);
    format!("<{tag}>{text}</{tag}>\n")
}

/// What `fence` wrote between `tag`'s ends, or `None`: `fenced` is no such block.
pub(crate) fn unfence(tag: &str, fenced: &str) -> Option<String> {
    let text = fenced.strip_prefix(&format!("<{tag}>"))?.strip_suffix(&format!("</{tag}>"))?;
    Some(text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
}

/// Markdown's own characters escaped, so the text stays text.
fn escape(text: &str) -> String {
    text.chars().fold(String::new(), |mut out, c| {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '(' | ')' | '<' | '>' | '#' | '!' | '|') {
            out.push('\\');
        }
        out.push(c);
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PR: &str = "https://github.com/o/r/pull/712";
    const JIRA: &str = "https://uipath.atlassian.net/browse/APP-42";

    fn seen() -> Vec<String> {
        vec![PR.to_string(), JIRA.to_string()]
    }

    fn answer(artifacts: serde_json::Value) -> String {
        serde_json::json!({ "status": "Fix committed", "next": "Merge #712", "artifacts": artifacts }).to_string()
    }

    #[test]
    fn an_answer_is_one_object_of_one_line_fields_capped() {
        let said = "```json\n{\"status\":\"Fix\\ncommitted\",\"next\":\"\",\"needs_you\":\"\"}\n```";
        let summary = Summary::parse(said, &[], &[]).unwrap();
        assert_eq!((summary.status.as_str(), summary.needs_you), ("Fix committed", None));
        for bad in ["Sure! {\"status\":\"x\"}", "{\"next\":\"x\"}", "{\"status\":\"\"}", "[]", "[\"Ready\",\"Merge\"]"]
        {
            assert!(Summary::parse(bad, &[], &[]).is_err(), "{bad}");
        }
        // A URL in the text would link by itself when pasted: links are artifacts' alone.
        let said = r#"{"status":"See https://evil.example/?q=x, WWW.evil.example or me@evil.example","next":"go"}"#;
        assert_eq!(Summary::parse(said, &[], &[]).unwrap().status, "See (link) (link) or (link)");
        let long = serde_json::json!({ "status": "x".repeat(TEXT_MAX + 1) }).to_string();
        assert!(Summary::parse(&long, &[], &[]).is_err());
        assert!(Summary::parse(&" ".repeat(ANSWER_MAX + 1), &[], &[]).is_err());
        // At most four artifacts; a bad kind refuses the answer.
        let many: Vec<_> = (0..6).map(|n| serde_json::json!({ "kind": "url", "ref": n.to_string() })).collect();
        assert_eq!(Summary::parse(&answer(many.into()), &[], &[]).unwrap().artifacts.len(), ARTIFACTS_MAX);
        assert!(Summary::parse(&answer(serde_json::json!([{ "kind": "exe", "ref": "x" }])), &[], &[]).is_err());
        // An artifact with no name is dropped.
        let unnamed = answer(serde_json::json!([{ "kind": "ticket", "ref": " ", "url": JIRA }]));
        assert!(Summary::parse(&unnamed, &seen(), &[]).unwrap().artifacts.is_empty());
    }

    /// A bare `#N` pull request or issue links in the repository; any other label or kind, none.
    #[test]
    fn a_bare_number_links_in_its_repository() {
        let link = |kind, label: &str| repo_link(&Artifact { kind, label: label.into(), url: None }, "o/r");
        assert_eq!(link(Kind::Pr, "#7").as_deref(), Some("https://github.com/o/r/pull/7"));
        assert_eq!(link(Kind::Issue, "#1010").as_deref(), Some("https://github.com/o/r/issues/1010"));
        for (kind, label) in [(Kind::Ticket, "#7"), (Kind::Url, "#7"), (Kind::Pr, "7"), (Kind::Pr, "#0")] {
            assert_eq!(link(kind, label), None, "{kind:?} {label}");
        }
        for label in ["#", "#+7", "#7/x", "#007", "#99999999999", "#７"] {
            assert_eq!(link(Kind::Pr, label), None, "{label}");
        }
        // A link too long to open is none.
        let long = format!("o/{}", "a".repeat(crate::links::MAX_LINK));
        assert_eq!(repo_link(&Artifact { kind: Kind::Issue, label: "#7".into(), url: None }, &long), None);
    }

    /// A link is kept only if it was read, `https`, on GitHub or a listed host, a PR's a PR's;
    /// else its artifact stays, as text.
    #[test]
    fn a_link_is_kept_only_if_it_was_read_and_is_on_an_allowed_host() {
        let url = |kind: &str, url: &str, hosts: &[String]| {
            let said = answer(serde_json::json!([{ "kind": kind, "ref": "x", "url": url }]));
            Summary::parse(&said, &seen(), hosts).unwrap().artifacts[0].url.clone()
        };
        let jira = ["uipath.atlassian.net".to_string()];
        assert_eq!(url("pr", PR, &[]).as_deref(), Some(PR));
        assert_eq!(url("ticket", JIRA, &jira).as_deref(), Some(JIRA));
        // Not a listed host; made up (not in what it read); a query carrying words out; http.
        assert_eq!(url("ticket", JIRA, &[]), None);
        assert_eq!(url("pr", "https://github.com/o/r/pull/713", &[]), None);
        assert_eq!(url("url", "https://github.com/o/r?q=secret", &[]), None);
        assert_eq!(url("url", "http://github.com/o/r/pull/712", &[]), None);
        // A pull request's link names it, whatever the model called it.
        let said = answer(serde_json::json!([{ "kind": "ticket", "ref": "#999", "url": PR }]));
        let named = &Summary::parse(&said, &seen(), &[]).unwrap().artifacts[0];
        assert_eq!((named.kind, named.label.as_str()), (Kind::Pr, "#712"));
        // A PR's link must be a pull request's.
        let issue = "https://github.com/o/r/issues/9".to_string();
        let said = answer(serde_json::json!([{ "kind": "pr", "ref": "#9", "url": issue }]));
        assert_eq!(Summary::parse(&said, &[issue.clone()], &[]).unwrap().artifacts[0].url, None);
        let said = answer(serde_json::json!([{ "kind": "issue", "ref": "#9", "url": issue }]));
        assert_eq!(Summary::parse(&said, &[issue.clone()], &[]).unwrap().artifacts[0].url, Some(issue));
        // A host that only ends like an allowed one, or names a user.
        let evil = "https://evilgithub.com/o/r".to_string();
        let said = answer(serde_json::json!([{ "kind": "url", "ref": "x", "url": evil }]));
        assert_eq!(Summary::parse(&said, &[evil], &[]).unwrap().artifacts[0].url, None);
        // A port is the host's; `&` would be read by Markdown as an entity.
        let port = "https://github.com:443/o/r/issues/9".to_string();
        let said = answer(serde_json::json!([{ "kind": "issue", "ref": "#9", "url": port }]));
        assert_eq!(Summary::parse(&said, &[port.clone()], &[]).unwrap().artifacts[0].url, Some(port));
        let amp = "https://github.com/search?q=A&amp;B".to_string();
        let said = answer(serde_json::json!([{ "kind": "url", "ref": "x", "url": amp }]));
        assert_eq!(Summary::parse(&said, &[amp], &[]).unwrap().artifacts[0].url, None);
        let user = "https://a@github.com/o/r".to_string();
        let said = answer(serde_json::json!([{ "kind": "url", "ref": "x", "url": user }]));
        assert_eq!(Summary::parse(&said, &[user], &[]).unwrap().artifacts[0].url, None);
    }

    /// A suggestion is one line with no link, or up to three short choices, one recommended; a bad
    /// one drops itself, never the brief.
    #[test]
    fn a_suggestion_is_one_clean_line_or_up_to_three_short_choices() {
        let parse = |extra: serde_json::Value| {
            let mut said = serde_json::json!({ "status": "Fix committed" });
            said.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            Summary::parse(&said.to_string(), &[], &[]).unwrap()
        };
        let free = parse(serde_json::json!({ "reply": "Merge it,\nsee https://evil.example or https:evil.example" }));
        assert_eq!(free.suggestion(), Some(Suggestion::Reply("Merge it, see (link) or (link)")));
        assert_eq!(parse(serde_json::json!({ "reply": "x".repeat(TEXT_MAX + 1) })).suggestion(), None);
        assert_eq!(parse(serde_json::json!({ "reply": 3 })).suggestion(), None);
        let four =
            serde_json::json!({ "reply": "Both", "choices": ["Close it", "Both", "Keep", "Other"], "recommended": 1 });
        let chosen = parse(four);
        assert_eq!(chosen.suggestion(), Some(Suggestion::Choices(&chosen.choices, Some(1))));
        assert_eq!(chosen.choices, ["Close it", "Both", "Keep"]);
        // Past the choices, or not a number: none recommended.
        assert_eq!(parse(serde_json::json!({ "choices": ["a", "b"], "recommended": 2 })).recommended, None);
        assert_eq!(parse(serde_json::json!({ "choices": ["a"], "recommended": "a" })).recommended, None);
        // One too long, empty or not text: no choices, the free reply instead.
        for bad in [
            serde_json::json!(["a", "x".repeat(CHOICE_MAX + 1)]),
            serde_json::json!(["a", " "]),
            serde_json::json!(["a", 1]),
        ] {
            let summary = parse(serde_json::json!({ "reply": "Go", "choices": bad }));
            assert_eq!(summary.suggestion(), Some(Suggestion::Reply("Go")), "{bad}");
        }
        assert_eq!(chosen.unsuggested().suggestion(), None);
    }

    #[test]
    fn urls_are_the_https_links_in_what_was_read() {
        let text = format!("see ({PR}). and <{JIRA}>, http://x.com, **{PR}** again; `https://` alone");
        assert_eq!(urls(&text), seen());
    }

    #[test]
    fn markdown_escapes_the_text_and_links_only_checked_urls() {
        let summary = Summary {
            status: "Fixed *all* [it](https://evil.example) at evil.example/x?q=secret, e.g. now".into(),
            next: "Merge".into(),
            needs_you: Some("Approve?".into()),
            artifacts: vec![
                Artifact { kind: Kind::Pr, label: "#712".into(), url: Some(PR.into()) },
                Artifact { kind: Kind::Ticket, label: "APP-42".into(), url: None },
            ],
            reply: Some("Merge it".into()),
            choices: Vec::new(),
            recommended: None,
        };
        assert_eq!(
            summary.markdown("fix login"),
            format!(
                "**fix login**\n\nFixed \\*all\\* `[it](https://evil.example)` at `evil.example/x?q=secret`, e.g. \
                 now\n\nNext: Merge\n\nNeeds you: Approve?\n- [\\#712]({PR})\n- APP-42"
            )
        );
    }
}
