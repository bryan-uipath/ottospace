//! A pane an agent's call opened (`open_file`, `web_open`), its transcript's row and the user's
//! click on it: the pane focused while it is there, else opened again.

use super::{Effect, Kind, Model, PaneId, web};
use crate::ax_web::same_address;
use crate::layout::Axis;
use crate::transcript::{Call, Entry, Item, Text, clean, cut};

pub(crate) const USERS_ALONE: &str = "only the user opens a call's pane again";
/// The calls' tools, as each runner's transcript names them (`station::tool_label`).
const OPEN_FILE: &str = "ottospace_task/open_file";
pub const WEB_OPEN: &str = "ottospace_task/web_open";

/// What a call opened, from its input.
#[derive(Clone, Debug, PartialEq)]
pub enum Opened {
    File { path: String },
    Web { url: String, profile: Option<String> },
}

/// Whether `tool` opens a pane: its call is its own row, never folded in a run of calls.
pub fn opens(tool: &str) -> bool {
    [OPEN_FILE, WEB_OPEN].contains(&tool)
}

/// What `item` opened. `None`: another call, one that failed or still runs, or an address no pane takes.
pub fn opened(item: &Item) -> Option<Opened> {
    let Entry::Tool { tool, state: Call::Done, detail, .. } = &item.entry else { return None };
    if !opens(tool) {
        return None;
    }
    read(tool, detail)
}

fn read(tool: &str, detail: &Text) -> Option<Opened> {
    // Codex's call keeps its input's JSON; Claude Code's keeps the path alone (`glance::call_detail`).
    let input: Option<serde_json::Value> = serde_json::from_str(detail.text()).ok();
    let text = |key: &str| input.as_ref()?[key].as_str();
    if tool == OPEN_FILE {
        let path = text("path").unwrap_or(detail.text());
        let path = Some(path).filter(|path| crate::viewer::sound(path))?;
        return Some(Opened::File { path: path.into() });
    }
    // As the call read it (`ax_web::agent_address`): `localhost:3000` too, never a file.
    let url = web::address(text("url")?).filter(|url| web::web_url(url).is_some())?;
    Some(Opened::Web { url, profile: text("profile").and_then(web::profile_name) })
}

impl Opened {
    /// Its row's words, cleaned, credential-shaped parts hidden: a path relative to `repo`, an address.
    pub fn label(&self, repo: Option<&str>) -> String {
        let line = match self {
            Opened::File { path } => crate::gist::path_line(path, repo),
            Opened::Web { url, .. } => crate::secrets::hide(&clean(url)),
        };
        cut(&line, crate::gist::MAX_LINE).to_string()
    }
}

impl Model {
    /// The pane showing `opened`, one on show first; not a closing workspace's, nor a file's diff.
    pub fn opened_pane(&self, opened: &Opened) -> Option<PaneId> {
        self.pane_where(|pane| match (opened, &pane.kind) {
            (Opened::File { path }, Kind::File { path: of }) => {
                of == path && !self.viewers.get(&pane.id).is_some_and(|view| view.diff)
            }
            (Opened::File { path }, Kind::Web { url, .. }) => web::file_path(url).as_deref() == Some(path),
            (Opened::Web { url, profile }, Kind::Web { url: now, profile: of }) => {
                // Where its first load landed is still its page: a redirect, not the user gone elsewhere.
                let landed = self.agent.landed.get(&pane.id);
                let asked = landed.filter(|(_, at)| at == now).map_or(now, |(asked, _)| asked);
                of == profile && (same_address(now, url) || same_address(asked, url))
            }
            _ => false,
        })
    }

    /// `Reopen`: its pane focused, else a new one beside the focused pane. `page`: the file draws as a
    /// web page.
    pub(super) fn reopen(&mut self, opened: Opened, page: bool, effects: &mut Vec<Effect>) {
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
            Opened::File { path } => match web::address(&path).filter(|_| page) {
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
        Opened::File { path: path.into() }
    }

    fn web(url: &str, profile: Option<&str>) -> Opened {
        Opened::Web { url: url.into(), profile: profile.map(Into::into) }
    }

    #[test]
    fn a_call_says_what_it_opened() {
        let of = |tool, input: &str| read(tool, &Text::new(input));
        assert_eq!(of(OPEN_FILE, r#"{"path":"/w/app/a.html","tab":true}"#), Some(file("/w/app/a.html")));
        assert_eq!(of(OPEN_FILE, "/w/app/a.html"), Some(file("/w/app/a.html")), "Claude Code's: the path alone");
        assert_eq!(of(OPEN_FILE, r#"{"path":"a.html"}"#), None, "not absolute");
        let page = "https://example.com/a";
        assert_eq!(of(WEB_OPEN, r#"{"url":"https://example.com/a","profile":"Work"}"#), Some(web(page, Some("work"))));
        assert_eq!(of(WEB_OPEN, r#"{"url":"localhost:3000"}"#), Some(web("http://localhost:3000", None)));
        assert_eq!(of(WEB_OPEN, r#"{"url":"file:///etc/passwd"}"#), None);
        assert_eq!(of(WEB_OPEN, r#"{"url":"javascript:alert(1)"}"#), None);
        assert_eq!(of(WEB_OPEN, r#"{"url":"https://exa"#), None, "cut");
        assert_eq!(file("/w/app/out/a.html").label(Some("/w/app")), "out/a.html");
    }

    #[test]
    fn a_closed_pane_opens_again_and_an_open_one_is_focused() {
        let page = web("https://example.com", Some("work"));
        for (opened, page) in [(file("/w/app/a.md"), false), (file("/w/app/a.html"), true), (page, false)] {
            let mut m = Model::default();
            let from = m.focused;
            let count = m.panes.len();
            let again = Action::Reopen { opened: opened.clone(), page };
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
        m.update(Action::Reopen { opened: web("https://example.com/a", None), page: false });
        assert_eq!(m.opened_pane(&web("https://example.com/a", Some("work"))), None);
        assert!(m.opened_pane(&web("https://Example.com/a", None)).is_some());
        assert_eq!(m.opened_pane(&web("https://example.com/a/", None)), None, "another page");
    }

    #[test]
    fn a_page_redirected_as_it_loads_is_still_the_calls_until_the_user_leaves_it() {
        let mut m = Model::default();
        let call = web("http://example.com/start", None);
        m.update(Action::Reopen { opened: call.clone(), page: false });
        let pane = m.opened_pane(&call).expect("its pane");
        let mut at = |url: &str| {
            m.update(Action::WebAt { pane, url: url.into() }.sent_by(Origin::System));
            m.opened_pane(&call)
        };
        assert_eq!(at("https://example.com/login"), Some(pane), "a redirect");
        assert_eq!(at("https://example.com/other"), None, "the user went on");
    }
}
