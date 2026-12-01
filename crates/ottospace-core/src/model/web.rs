//! A web pane's address and history: the user types where it goes (its address, a field in its
//! header) and steps back, forward or reloads; the page says where it went.

use serde::{Deserialize, Serialize};

use super::{Effect, Kind, Model, PaneId};
use crate::edit::{Edit, Field};
use crate::marks::MarkInput;

/// Why a client's address, step or field key is refused: a page goes where the user says.
pub(crate) const USERS_ALONE: &str = "only the user takes a web page somewhere";
/// Why a client's word of where a page went is refused.
pub(crate) const SHELLS_ALONE: &str = "only the page says where it went";

/// The longest address typed: a browser's own limit is near this.
const MAX_ADDRESS: usize = 8192;

/// A step through a page's history, or a reload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebStep {
    Back,
    Forward,
    Reload,
}

/// What a typed address opens: as typed with `http` or `https`, else with `https://` before it
/// (`example.com/a`). None: another scheme (`file:`, `javascript:`), spaces, or nothing.
pub(crate) fn address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() || typed.contains(char::is_whitespace) {
        return None;
    }
    let lower = typed.to_ascii_lowercase();
    let full = if lower.starts_with("http://") || lower.starts_with("https://") {
        typed.to_string()
    } else if typed.contains("://") || lower.split_once(':').is_some_and(|(scheme, _)| !scheme.contains('.')) {
        // `javascript:x`, `file:///etc`: a scheme of its own, not a host. (`localhost:3000` has a
        // port, no dot: it is let through below as a host.)
        if !lower.starts_with("localhost:") {
            return None;
        }
        format!("http://{typed}")
    } else {
        format!("https://{typed}")
    };
    match crate::links::target(&full, None) {
        Some(crate::links::Target::Web(url)) => Some(url),
        _ => None,
    }
}

impl Model {
    /// The user's click on web pane `pane`'s address: its URL in a field there, all selected.
    pub(crate) fn web_address_edit(&mut self, pane: PaneId) {
        let Some(Kind::Web { url }) = self.pane(pane).map(|p| &p.kind) else { return };
        if !self.mark_input_may_start() {
            return;
        }
        let mut text = Field::new(url, MAX_ADDRESS);
        text.apply(Edit::SelectAll);
        self.mark_input = Some(MarkInput::Address { pane, text });
    }

    /// ↵ in the address: a web address goes (`Effect::WebLoad`) and is the pane's; anything else
    /// leaves the field open, as typed.
    pub(crate) fn web_address_submit(&mut self, pane: PaneId, typed: &str, effects: &mut Vec<Effect>) {
        let Some(url) = address(typed) else { return };
        self.mark_input = None;
        if let Some(found) = self.panes.iter_mut().find(|p| p.id == pane)
            && let Kind::Web { url: was } = &mut found.kind
        {
            *was = url.clone();
            effects.push(Effect::WebLoad { pane, url });
        }
    }

    /// The page of web pane `pane` went to `url` (a link, its history): kept as its own, a web
    /// address only.
    pub(crate) fn web_at(&mut self, pane: PaneId, url: &str) {
        let Some(crate::links::Target::Web(url)) = crate::links::target(url, None) else { return };
        if let Some(found) = self.panes.iter_mut().find(|p| p.id == pane)
            && let Kind::Web { url: was } = &mut found.kind
        {
            *was = url;
        }
    }

    /// An address typed for a pane that closed meanwhile: the typing ends.
    pub(crate) fn settle_web_address(&mut self) {
        if let Some(MarkInput::Address { pane, .. }) = &self.mark_input
            && !self.panes.iter().any(|p| p.id == *pane)
        {
            self.mark_input = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};

    fn web(m: &mut Model) -> PaneId {
        m.update(Action::LinkOpen { url: "https://example.com/a".into(), pane: None });
        m.panes.iter().find(|p| matches!(p.kind, Kind::Web { .. })).map(|p| p.id).unwrap_or_default()
    }

    fn url(m: &Model, pane: PaneId) -> Option<String> {
        match &m.pane(pane)?.kind {
            Kind::Web { url } => Some(url.clone()),
            _ => None,
        }
    }

    #[test]
    fn an_address_is_a_web_page_and_nothing_else() {
        assert_eq!(address("example.com/a"), Some("https://example.com/a".into()));
        assert_eq!(address("  http://example.com  "), Some("http://example.com".into()));
        assert_eq!(address("HTTPS://Example.com"), Some("HTTPS://Example.com".into()));
        assert_eq!(address("localhost:3000/x"), Some("http://localhost:3000/x".into()));
        for refused in ["", "two words", "javascript:alert(1)", "file:///etc/passwd", "data:text/html,x", "about:blank"]
        {
            assert_eq!(address(refused), None, "{refused}");
        }
    }

    #[test]
    fn the_user_types_an_address_and_the_page_goes_there() {
        let mut m = Model::default();
        let pane = web(&mut m);
        m.update(Action::WebAddressEdit { pane });
        assert_eq!(
            m.field().map(|(of, f)| (of, f.text().to_string())),
            Some(("address", "https://example.com/a".into()))
        );
        m.update(Action::FieldEdit { edit: Edit::Insert("example.org/b".into()) });
        let effects = m.update(Action::MarkSubmit);
        assert_eq!(effects, [Effect::WebLoad { pane, url: "https://example.org/b".into() }]);
        assert_eq!(url(&m, pane).as_deref(), Some("https://example.org/b"));
        assert!(m.mark_input.is_none());
        // Not a web address: the field stays, nothing loads.
        m.update(Action::WebAddressEdit { pane });
        m.update(Action::FieldEdit { edit: Edit::Insert("javascript:alert(1)".into()) });
        assert_eq!(m.update(Action::MarkSubmit), []);
        assert!(m.field().is_some());
        // Esc leaves it as it was.
        m.update(Action::MarkCancel);
        assert_eq!(url(&m, pane).as_deref(), Some("https://example.org/b"));
    }

    #[test]
    fn only_the_user_steers_a_page_and_only_the_shell_says_where_it_went() {
        let mut m = Model::default();
        let pane = web(&mut m);
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.refusal(&Action::WebAddressEdit { pane }, origin), Some(USERS_ALONE));
            assert_eq!(m.refusal(&Action::WebStep { pane, step: WebStep::Back }, origin), Some(USERS_ALONE));
        }
        assert_eq!(
            m.update(Action::WebStep { pane, step: WebStep::Back }),
            [Effect::WebGo { pane, step: WebStep::Back }]
        );
        assert_eq!(
            m.refusal(&Action::WebAt { pane, url: "https://x.example".into() }, Origin::Socket),
            Some(SHELLS_ALONE)
        );
        m.update(Action::WebAt { pane, url: "https://example.net/c".into() }.sent_by(Origin::System));
        assert_eq!(url(&m, pane).as_deref(), Some("https://example.net/c"));
        // Not a web address (a page's `about:blank`): kept as it was.
        m.update(Action::WebAt { pane, url: "about:blank".into() }.sent_by(Origin::System));
        assert_eq!(url(&m, pane).as_deref(), Some("https://example.net/c"));
        // A client types in no address the user opened.
        m.update(Action::WebAddressEdit { pane });
        assert_eq!(m.refusal(&Action::FieldEdit { edit: Edit::Insert("x".into()) }, Origin::Socket), Some(USERS_ALONE));
    }
}
