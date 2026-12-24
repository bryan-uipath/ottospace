//! Apps the user makes: a folder each in `<home>/apps`, its page drawn in a pane (`web::Page::App`),
//! no network in it (`docs/ai/apps/plan.md`). Here: the section's list, what a page may ask
//! (`ask`) and what it keeps (`Store`). "Applet" in code: "app" is another app's window.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::theme::{self, Theme, Token};

/// The most apps listed: a folder is input.
pub const MAX_APPS: usize = 200;
/// The longest key, one value's JSON and one app's values together, in bytes.
const MAX_KEY: usize = 200;
const MAX_VALUE: usize = 1 << 20;
pub const MAX_STORE: usize = 16 << 20;
/// The longest line a page may send: a value, escaped, and its ask.
const MAX_ASK: usize = 2 * MAX_VALUE + 1024;

/// Why a client's open is refused: an app is the user's to start.
pub const USERS_ALONE: &str = "only the user opens an app";

/// One app: a folder with an `app.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// Its folder's name (`is_id`), and its page's own host: `ottospace://app-<id>`.
    pub id: String,
    /// `app.json`'s `name`, else its id.
    pub name: String,
    /// Why it does not open, if it does not.
    pub why: Option<String>,
}

/// The section's list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Apps {
    /// There is a home, and the `apps` flag is on: the section shows.
    pub on: bool,
    pub listed: Vec<App>,
}

impl Apps {
    /// A read: names cleaned, by name, at most `MAX_APPS`.
    pub fn set(&mut self, on: bool, mut listed: Vec<App>) {
        listed.retain(|app| is_id(&app.id));
        for app in &mut listed {
            app.name = crate::ax::truncate(&crate::spoken::one_line(&app.name), 80);
            if app.name.trim().is_empty() {
                app.name = app.id.clone();
            }
        }
        listed.sort_by_key(|app| (app.name.to_lowercase(), app.id.clone()));
        listed.dedup_by(|a, b| a.id == b.id);
        listed.truncate(MAX_APPS);
        (self.on, self.listed) = (on, listed);
    }

    /// App `id`'s name, else its id.
    pub fn name<'a>(&'a self, id: &'a str) -> &'a str {
        self.listed.iter().find(|app| app.id == id).map_or(id, |app| &app.name)
    }
}

/// Whether `id` names an app: a host's label, so no two spellings of one host. e.g. `stand-up`.
pub fn is_id(id: &str) -> bool {
    let plain = id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    plain && !id.is_empty() && id.len() <= 50 && !id.starts_with('-') && !id.ends_with('-')
}

/// Why an ask is refused, as the page is told (`error.code`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    BadInput,
    TooBig,
    /// What it keeps could not be read or written.
    Unavailable,
}

impl Refused {
    pub fn code(self) -> &'static str {
        match self {
            Refused::BadInput => "bad_input",
            Refused::TooBig => "too_big",
            Refused::Unavailable => "unavailable",
        }
    }
}

/// What a page may ask of ottospace: a closed set.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// It has drawn.
    Ready,
    Get {
        key: String,
    },
    /// `value` as JSON text; `null` takes the key out.
    Set {
        key: String,
        value: String,
    },
}

/// A page's ask: answered by its document's `token` and its `id`, so an answer to a document
/// loaded before is dropped by the one there now.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub token: String,
    pub id: u64,
    pub call: Result<Call, Refused>,
}

/// A page's line as an ask. None: it names no document and id to answer.
pub fn ask(line: &str) -> Option<Ask> {
    // Not read at all: its page is told nothing, and `otto.js` refuses one this long itself.
    if line.len() > MAX_ASK {
        return None;
    }
    let line: Value = serde_json::from_str(line).ok()?;
    let token = line["token"].as_str().filter(|t| t.len() == 16 && t.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let (token, id) = (token.to_string(), line["id"].as_u64()?);
    let key = || match line["key"].as_str() {
        Some(key) if !key.is_empty() && key.len() <= MAX_KEY => Ok(key.to_string()),
        _ => Err(Refused::BadInput),
    };
    let call = match line["op"].as_str() {
        Some("ready") => Ok(Call::Ready),
        Some("get") => key().map(|key| Call::Get { key }),
        Some("set") => key().and_then(|key| {
            let value = line.get("value").ok_or(Refused::BadInput)?.to_string();
            if value.len() > MAX_VALUE { Err(Refused::TooBig) } else { Ok(Call::Set { key, value }) }
        }),
        _ => Err(Refused::BadInput),
    };
    Some(Ask { token, id, call })
}

/// The theme's colours an app is told, by variable: `var(--otto-ground)`.
const INKS: [(&str, Token); 12] = [
    ("ground", theme::BACKGROUND),
    ("raised", theme::RAISED),
    ("well", theme::WELL),
    ("selected", theme::SELECTED),
    ("border", theme::BORDER),
    ("border-strong", theme::BORDER_STRONG),
    ("text", theme::TEXT),
    ("muted", theme::MUTED),
    ("accent", theme::PRIMARY),
    ("ok", theme::DONE),
    ("warn", theme::WARNING),
    ("error", theme::ERROR),
];

/// The style before an app's own: `theme`'s colours, and a page in them until the app says more.
/// Values are numbers printed: no text of a theme's file.
pub fn css(theme: &Theme) -> String {
    let inks: String = INKS.iter().map(|(name, token)| format!("--otto-{name}:#{:06x};", theme.hex(*token))).collect();
    format!(
        ":root{{color-scheme:dark;{inks}}}body{{margin:0;background:var(--otto-ground);color:var(--otto-text);\
         font:14px/1.5 -apple-system,system-ui,sans-serif}}"
    )
}

/// What an app keeps: JSON values by key, as text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Store(BTreeMap<String, String>);

impl Store {
    /// Its file's text (`text`). `Err`: not one of ours, so never written over.
    pub fn read(text: &str) -> Result<Self, Refused> {
        let kept: BTreeMap<String, Value> = serde_json::from_str(text).map_err(|_| Refused::Unavailable)?;
        Ok(Self(kept.into_iter().map(|(key, value)| (key, value.to_string())).collect()))
    }

    /// As its file is written: one JSON object.
    pub fn text(&self) -> String {
        let pairs: Vec<String> = self.0.iter().map(|(key, value)| format!("{}:{value}", Value::from(&**key))).collect();
        format!("{{{}}}", pairs.join(","))
    }

    /// The value at `key` as JSON text; none: `null`.
    pub fn get(&self, key: &str) -> &str {
        self.0.get(key).map_or("null", String::as_str)
    }

    /// Keeps `value` at `key` (`null`: takes it out), and whether that changed anything. Refused past
    /// `MAX_STORE`, what is there kept.
    pub fn set(&mut self, key: String, value: String) -> Result<bool, Refused> {
        if value == "null" {
            return Ok(self.0.remove(&key).is_some());
        }
        if self.0.get(&key) == Some(&value) {
            return Ok(false);
        }
        let others = self.0.iter().filter(|(of, _)| **of != key);
        let bytes: usize = others.map(|(key, value)| key.len() + value.len()).sum();
        if bytes + key.len() + value.len() > MAX_STORE {
            return Err(Refused::TooBig);
        }
        self.0.insert(key, value);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::ListRow;
    use crate::model::web::Page;
    use crate::model::{Action, Kind, Model, Origin, Section};

    fn app(id: &str, name: &str) -> App {
        App { id: id.into(), name: name.into(), why: None }
    }

    #[test]
    fn an_id_is_one_spelling_of_a_host() {
        assert!(["a", "stand-up", "2048"].into_iter().all(is_id));
        assert!(!["", "-a", "a-", "Stand-up", "a.b", "a/b", "..", "é", &"a".repeat(51)].into_iter().any(is_id));
    }

    #[test]
    fn a_page_asks_only_from_the_closed_set() {
        let read = |rest: &str| ask(&format!(r#"{{"token":"0123456789abcdef","id":7,{rest}}}"#));
        let call = |rest: &str| read(rest).unwrap().call;
        assert_eq!(call(r#""op":"ready""#), Ok(Call::Ready));
        assert_eq!(call(r#""op":"get","key":"names""#), Ok(Call::Get { key: "names".into() }));
        let set = Call::Set { key: "names".into(), value: r#"["Ana"]"#.into() };
        assert_eq!(call(r#""op":"set","key":"names","value":["Ana"]"#), Ok(set));
        for bad in [r#""op":"run""#, r#""op":"get""#, r#""op":"get","key":"""#, r#""op":"set","key":"a""#] {
            assert_eq!(call(bad), Err(Refused::BadInput), "{bad}");
        }
        let long = format!(r#""op":"set","key":"a","value":"{}""#, "x".repeat(MAX_VALUE));
        assert_eq!(call(&long), Err(Refused::TooBig));
        for nameless in ["", "null", "{}", r#"{"token":"x","id":1,"op":"ready"}"#, r#"{"id":1,"op":"ready"}"#] {
            assert_eq!(ask(nameless), None, "{nameless}");
        }
    }

    #[test]
    fn a_store_keeps_what_was_set_and_reads_its_own_text() {
        let mut store = Store::default();
        assert_eq!(store.get("names"), "null");
        assert_eq!(store.set("names".into(), r#"["Ana"]"#.into()), Ok(true));
        assert_eq!(store.set("names".into(), r#"["Ana"]"#.into()), Ok(false), "the same again writes nothing");
        assert_eq!(store.set("a \"key\"".into(), "1".into()), Ok(true));
        assert_eq!(Store::read(&store.text()), Ok(store.clone()));
        assert_eq!(store.set("names".into(), "null".into()), Ok(true));
        assert_eq!((store.get("names"), store.text().as_str()), ("null", r#"{"a \"key\"":1}"#));
        assert_eq!(Store::read("not ours"), Err(Refused::Unavailable));
    }

    #[test]
    fn an_apps_colours_are_the_themes() {
        let css = css(&Theme::DARK);
        assert!(css.starts_with(":root{color-scheme:dark;--otto-ground:#09090b;"), "{css}");
        assert!(css.contains("--otto-error:#ff8484;}body{margin:0;"), "{css}");
    }

    #[test]
    fn a_full_store_refuses_and_keeps_what_it_has() {
        let mut store = Store::default();
        let value = format!("\"{}\"", "x".repeat(MAX_VALUE - 2));
        for at in 0..15 {
            assert_eq!(store.set(format!("k{at}"), value.clone()), Ok(true));
        }
        assert_eq!(store.set("last".into(), value.clone()), Err(Refused::TooBig));
        assert_eq!(store.get("last"), "null");
        assert_eq!(store.set("k0".into(), "1".into()), Ok(true), "one there already may shrink");
    }

    #[test]
    fn the_section_lists_apps_by_name_and_a_row_opens_one_once() {
        let mut m = Model::default();
        let open = Action::ToggleSection { section: Section::Apps };
        m.update(open.clone());
        assert!(!m.sections().contains(&Section::Apps) && m.sidebar().is_none(), "no home, no section");
        let listed = vec![app("wheel", "Wheel"), app("notes", ""), app("../x", "out"), app("draw", "draw\nit")];
        m.update(Action::SetApplets { on: true, listed }.sent_by(Origin::System));
        m.update(open);
        let names: Vec<&str> = m.applets.listed.iter().map(|a| a.name.as_str()).collect();
        assert_eq!((m.sidebar(), names), (Some(Section::Apps), vec!["draw it", "notes", "Wheel"]));
        assert_eq!(m.list_rows(), ["draw", "notes", "wheel"].map(|id| ListRow::Applet(id.into())));

        let page = Page::App { id: "wheel".into() };
        m.update(Action::PageOpen { page: page.clone() });
        let pane = m.page_pane(&page);
        assert!(pane.is_some() && m.focused == pane);
        assert_eq!(m.page_title(&page), "Wheel");
        m.update(Action::PageOpen { page: page.clone() });
        let kinds = m.panes.iter().filter(|p| p.kind == Kind::Page { page: page.clone() });
        assert_eq!(kinds.count(), 1, "the pane there is focused, not another made");
        m.update(Action::PageOpen { page: Page::App { id: "gone".into() } });
        assert_eq!(m.page_pane(&Page::App { id: "gone".into() }), None);

        m.update(Action::SetApplets { on: false, listed: Vec::new() }.sent_by(Origin::System));
        assert!(!m.sections().contains(&Section::Apps) && m.sidebar().is_none());
    }

    #[test]
    fn only_the_user_opens_an_app() {
        let mut m = Model::default();
        let open = Action::PageOpen { page: Page::App { id: "wheel".into() } };
        assert_eq!(m.refusal(&open, Origin::Socket), Some(USERS_ALONE));
        // Nor by ↵ on its row; the user's opens it.
        m.update(Action::SetApplets { on: true, listed: vec![app("wheel", "Wheel")] }.sent_by(Origin::System));
        m.update(Action::ToggleSection { section: Section::Apps });
        let choose = Action::ListChoose { axis: crate::layout::Axis::Right };
        assert_eq!(m.refusal(&choose, Origin::Socket), Some(USERS_ALONE));
        m.update(choose.clone().sent_by(Origin::Socket));
        assert!(m.panes.iter().all(|p| !matches!(p.kind, Kind::Page { .. })));
        m.update(choose.sent_by(Origin::User));
        assert!(m.panes.iter().any(|p| matches!(p.kind, Kind::Page { .. })));
        assert_eq!(open.feature(), Some(crate::features::Feature::Apps));
    }
}
