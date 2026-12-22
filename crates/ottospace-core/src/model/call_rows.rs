//! The ottospace tools whose calls are drawn as what they did, not as a call: the one table
//! (`SPECIAL`) that the grouping, the session readers, both drawings and the click ask. A new tool is an
//! entry here, and a `Go` if a click on its row goes somewhere.

use serde::Serialize;

use super::{Effect, Kind, Model, PaneId, web};
use crate::ax_web::same_address;
use crate::layout::Axis;
use crate::transcript::{Call, Entry, Item, clean, cut};

pub(crate) const USERS_ALONE: &str = "only the user goes where a call's row leads";

/// Which half of a call its row is read from, kept whole for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeps {
    Input,
    Reply,
}

/// A tool whose call is its own row, never folded in a run of calls.
pub struct Special {
    /// As each runner's transcript names it (`station::tool_label`).
    pub tool: &'static str,
    pub keeps: Keeps,
    /// Where a click on its row goes, from what it keeps; `None`: its row is drawn by its own module.
    pub go: Option<fn(&str) -> Option<Go>>,
}

const SPECIAL: &[Special] = &[
    Special { tool: crate::evidence::TOOL, keeps: Keeps::Reply, go: None },
    Special { tool: crate::drafts::TOOL, keeps: Keeps::Reply, go: None },
    Special { tool: crate::memory::TOOL, keeps: Keeps::Input, go: None },
    Special { tool: "ottospace_task/open_file", keeps: Keeps::Input, go: Some(file) },
    Special { tool: "ottospace_task/web_open", keeps: Keeps::Input, go: Some(page) },
];

pub fn special(tool: &str) -> Option<&'static Special> {
    SPECIAL.iter().find(|special| special.tool == tool)
}

/// Where a click on a call's row goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    /// The pane it opened: focused while it is there, else opened again.
    Pane(Opened),
}

/// What a call opened. `page`: the shell's word that the file draws as a web page.
#[derive(Clone, Debug, PartialEq)]
pub enum Opened {
    File { path: String, page: bool },
    Web { url: String, profile: Option<String> },
}

/// A call's row that a click takes somewhere, as both drawings show it.
#[derive(Clone, Debug, PartialEq, Hash, Serialize)]
pub struct Link {
    pub mark: &'static str,
    /// `Opened out/report.html`: the agent's words in it are data.
    pub label: String,
    /// How it stands now, at the right: `open`, `Reopen`.
    pub said: &'static str,
    /// `said` is something to do: drawn bright.
    pub lit: bool,
}

/// Where `item`'s row goes. `None`: an ordinary call, one that failed or still runs, or nowhere.
pub fn go(item: &Item) -> Option<Go> {
    let Entry::Tool { tool, state: Call::Done, detail, output, .. } = &item.entry else { return None };
    let special = special(tool)?;
    let kept = match special.keeps {
        Keeps::Input => detail,
        Keeps::Reply => output.as_ref()?,
    };
    special.go?(kept.text())
}

/// `open_file`: Codex keeps its input's JSON, Claude Code the path alone (`glance::call_detail`).
fn file(input: &str) -> Option<Go> {
    let json: Option<serde_json::Value> = serde_json::from_str(input).ok();
    let path = json.as_ref().map_or(Some(input), |json| json["path"].as_str());
    let path = path.filter(|path| crate::viewer::sound(path))?;
    Some(Go::Pane(Opened::File { path: path.into(), page: false }))
}

/// `web_open`: its address as the call read it (`ax_web::agent_address`): `localhost:3000` too, never a file.
fn page(input: &str) -> Option<Go> {
    let json: serde_json::Value = serde_json::from_str(input).ok()?;
    let url = web::address(json["url"].as_str()?).filter(|url| web::web_url(url).is_some())?;
    Some(Go::Pane(Opened::Web { url, profile: json["profile"].as_str().and_then(web::profile_name) }))
}

impl Opened {
    /// Its words, cleaned, credential-shaped parts hidden: a path relative to `repo`, an address.
    fn label(&self, repo: Option<&str>) -> String {
        let line = match self {
            Opened::File { path, .. } => crate::gist::path_line(path, repo),
            Opened::Web { url, .. } => crate::secrets::hide(&clean(url)),
        };
        cut(&line, crate::gist::MAX_LINE).to_string()
    }
}

impl Model {
    /// `item`'s row, if a click takes it somewhere (`go`): a file's path relative to `repo`.
    pub fn call_link(&self, item: &Item, repo: Option<&str>) -> Option<Link> {
        Some(match go(item)? {
            Go::Pane(opened) => {
                let there = self.opened_pane(&opened).is_some();
                let said = if there { "open" } else { "Reopen" };
                Link { mark: "◫", label: format!("Opened {}", opened.label(repo)), said, lit: !there }
            }
        })
    }

    /// `CallGo`: the user's click on a call's row.
    pub(super) fn call_go(&mut self, go: Go, effects: &mut Vec<Effect>) {
        match go {
            Go::Pane(opened) => self.reopen(opened, effects),
        }
    }

    /// The pane showing `opened`, one on show first; not a closing workspace's, nor a file's diff.
    pub fn opened_pane(&self, opened: &Opened) -> Option<PaneId> {
        self.pane_where(|pane| match (opened, &pane.kind) {
            (Opened::File { path, .. }, Kind::File { path: of }) => {
                of == path && !self.viewers.get(&pane.id).is_some_and(|view| view.diff)
            }
            (Opened::File { path, .. }, Kind::Web { url, .. }) => web::file_path(url).as_deref() == Some(path),
            (Opened::Web { url, profile }, Kind::Web { url: now, profile: of }) => {
                // Where its first load landed is still its page: a redirect, not the user gone elsewhere.
                let landed = self.agent.landed.get(&pane.id);
                let asked = landed.filter(|(_, at)| at == now).map_or(now, |(asked, _)| asked);
                of == profile && (same_address(now, url) || same_address(asked, url))
            }
            _ => false,
        })
    }

    /// Its pane focused, else a new one beside the focused pane.
    fn reopen(&mut self, opened: Opened, effects: &mut Vec<Effect>) {
        // As a link's: the pane takes the keyboard.
        (self.list, self.rail_focus) = (None, None);
        if let Some(id) = self.opened_pane(&opened) {
            return self.focus(id, effects);
        }
        let kind = match opened {
            Opened::Web { url, profile } => match web::web_url(&url) {
                Some(url) => Kind::Web { url, profile },
                None => return,
            },
            Opened::File { path, page } => match web::address(&path).filter(|_| page) {
                Some(url) => Kind::Web { url, profile: None },
                None => return self.open_file(path, Axis::Right, None, false, None, false, effects),
            },
        };
        self.open(kind, Axis::Right, None, effects);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};

    fn file(path: &str) -> Opened {
        Opened::File { path: path.into(), page: false }
    }

    fn web(url: &str, profile: Option<&str>) -> Opened {
        Opened::Web { url: url.into(), profile: profile.map(Into::into) }
    }

    #[test]
    fn a_call_says_what_it_opened() {
        let of = |tool: &str, input: &str| {
            let go = special(&format!("ottospace_task/{tool}")).and_then(|special| special.go?(input));
            go.map(|Go::Pane(opened)| opened)
        };
        assert_eq!(of("open_file", r#"{"path":"/w/app/a.html","tab":true}"#), Some(file("/w/app/a.html")));
        assert_eq!(of("open_file", "/w/app/a.html"), Some(file("/w/app/a.html")), "Claude Code's: the path alone");
        assert_eq!(of("open_file", r#"{"path":"a.html"}"#), None, "not absolute");
        let page = "https://example.com/a";
        assert_eq!(
            of("web_open", r#"{"url":"https://example.com/a","profile":"Work"}"#),
            Some(web(page, Some("work")))
        );
        assert_eq!(of("web_open", r#"{"url":"localhost:3000"}"#), Some(web("http://localhost:3000", None)));
        assert_eq!(of("web_open", r#"{"url":"file:///etc/passwd"}"#), None);
        assert_eq!(of("web_open", r#"{"url":"javascript:alert(1)"}"#), None);
        assert_eq!(of("web_open", r#"{"url":"https://exa"#), None, "cut");
        assert_eq!(file("/w/app/out/a.html").label(Some("/w/app")), "out/a.html");
    }

    #[test]
    fn a_closed_pane_opens_again_and_an_open_one_is_focused() {
        let page = web("https://example.com", Some("work"));
        let html = Opened::File { path: "/w/app/a.html".into(), page: true };
        for opened in [file("/w/app/a.md"), html, page] {
            let mut m = Model::default();
            let from = m.focused;
            let count = m.panes.len();
            let again = Action::CallGo { go: Go::Pane(opened.clone()) };
            // A client's opens nothing.
            m.update(again.clone().sent_by(Origin::Socket));
            assert_eq!((m.panes.len(), m.opened_pane(&opened)), (count, None));
            m.update(again.clone());
            let first = m.opened_pane(&opened);
            assert!(first.is_some() && m.focused == first, "{opened:?}");
            // Open: the same pane, focused.
            m.focused = from;
            m.update(again.clone());
            assert_eq!((m.panes.len(), m.focused), (count + 1, first), "{opened:?}");
            // Closed: opened again.
            m.update(Action::Close { pane: None });
            assert_eq!(m.opened_pane(&opened), None);
            m.update(again);
            assert!(m.opened_pane(&opened).is_some_and(|id| m.focused == Some(id)), "{opened:?}");
        }
    }

    #[test]
    fn a_page_in_another_profile_is_not_the_calls() {
        let mut m = Model::default();
        m.update(Action::CallGo { go: Go::Pane(web("https://example.com/a", None)) });
        assert_eq!(m.opened_pane(&web("https://example.com/a", Some("work"))), None);
        assert!(m.opened_pane(&web("https://Example.com/a", None)).is_some());
        assert_eq!(m.opened_pane(&web("https://example.com/a/", None)), None, "another page");
    }

    #[test]
    fn a_page_redirected_as_it_loads_is_still_the_calls_until_the_user_leaves_it() {
        let mut m = Model::default();
        let call = web("http://example.com/start", None);
        m.update(Action::CallGo { go: Go::Pane(call.clone()) });
        let pane = m.opened_pane(&call).expect("its pane");
        let mut at = |url: &str| {
            m.update(Action::WebAt { pane, url: url.into() }.sent_by(Origin::System));
            m.opened_pane(&call)
        };
        assert_eq!(at("https://example.com/login"), Some(pane), "a redirect");
        assert_eq!(at("https://example.com/other"), None, "the user went on");
    }
}
