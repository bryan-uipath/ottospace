//! A pane an agent's call opened (`open_file`, `web_open`), its transcript's row and the user's
//! click on it: the pane focused while it is there, else opened again.

use super::{Effect, Kind, Model, PaneId, web};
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
pub(crate) fn opens(tool: &str) -> bool {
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
    let url = web::web_url(text("url")?)?;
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
        let (path, url) = match opened {
            Opened::File { path } => (Some(path.as_str()), None),
            Opened::Web { url, profile } => (None, Some((url, profile))),
        };
        // A page's address once loaded ends in `/`: `https://example.com/`.
        let bare = |url: &str| url.trim_end_matches('/').to_string();
        let on = |kind: &Kind, id: PaneId| match kind {
            Kind::File { path: of } => {
                path == Some(of.as_str()) && !self.viewers.get(&id).is_some_and(|view| view.diff)
            }
            Kind::Web { url: of, profile: in_ } => match url {
                Some((url, profile)) => bare(of) == bare(url) && in_ == profile,
                None => path.is_some() && web::file_path(of).as_deref() == path,
            },
            _ => false,
        };
        let open: Vec<PaneId> =
            self.panes.iter().filter(|p| on(&p.kind, p.id) && !self.in_closing(p.id)).map(|p| p.id).collect();
        let shown = self.shown_panes();
        open.iter().find(|id| shown.contains(id)).or(open.first()).copied()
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
        assert!(m.opened_pane(&web("https://example.com/a/", None)).is_some());
    }
}
