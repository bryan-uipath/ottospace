//! The front matter of a project's note (`docs/ai/beyond-repos/plan.md`, "Front matter and links"): its icon,
//! priority, due date and links. Read only; other keys, and values that cannot be read, change nothing.

use unicode_segmentation::UnicodeSegmentation;

use crate::calendar::reply::date_day;
use crate::calendar::{month_name, weekday_name};
use crate::ics::civil;

/// The most links of a project kept.
const MAX_LINKS: usize = 20;

/// What a project's note says of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Front {
    /// Drawn in the folder's place: one character, as an emoji.
    pub icon: Option<String>,
    /// 1 (first) to 3.
    pub priority: Option<u8>,
    /// The day it is due, in days since 1970.
    pub due: Option<i64>,
    pub links: Vec<NoteLink>,
    /// The keys there whose value could not be read: `due`.
    pub unread: Vec<&'static str>,
}

/// One of `links`, as written, and what is there.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteLink {
    pub text: String,
    pub place: To,
}

/// Where a link goes: the shell looks (`read` gives every path as `Gone`).
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    /// A web page, by its address.
    Web(String),
    /// A folder: a terminal opens there.
    Folder(String),
    File(String),
    /// Nothing is there now.
    Gone,
}

/// How near a due date is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Near {
    Past,
    /// Today, or in the next 6 days.
    Week,
    Later,
}

/// `text`'s front matter: the lines between a first line `---` and the next one. Not closed: none, its `---` is a rule.
pub fn read(text: &str) -> Front {
    let mut lines = text.lines().map(str::trim_end);
    let opened = lines.next() == Some("---");
    let mut block: Vec<&str> = Vec::new();
    if !opened
        || !lines.any(|line| {
            line == "---" || {
                block.push(line);
                false
            }
        })
    {
        return Front::default();
    }
    let mut front = Front::default();
    for (at, line) in block.iter().enumerate() {
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = scalar(value);
        // A key with no value yet is no mistake.
        let mut bad =
            |key, read: bool| (!read && (!value.is_empty() || key == "links")).then(|| front.unread.push(key));
        match key {
            "icon" => {
                front.icon = icon(value);
                bad("icon", front.icon.is_some());
            }
            "priority" => {
                front.priority = value.trim_start_matches(['p', 'P']).parse().ok().filter(|n| (1..=3).contains(n));
                bad("priority", front.priority.is_some());
            }
            "due" => {
                front.due = date_day(value);
                bad("due", front.due.is_some());
            }
            "links" => {
                let own = match value.strip_prefix('[').map(|list| list.strip_suffix(']').unwrap_or(list)) {
                    Some(list) => items(list),
                    None => vec![value],
                };
                let under = block[at + 1..].iter().map(|line| line.trim_start());
                // An empty item, a comment and a blank line end no list.
                let blank = |line: &str| (line.is_empty() || line == "-" || line.starts_with('#')).then_some("");
                let under = under.map_while(|line| line.strip_prefix("- ").or(blank(line)));
                let texts = own.into_iter().chain(under).map(scalar).filter(|text| !text.is_empty());
                let links: Vec<_> = texts.take(MAX_LINKS).map(link).collect();
                bad("links", links.iter().all(Option::is_some));
                front.links = links.into_iter().flatten().collect();
            }
            _ => {}
        }
    }
    front
}

/// A value without its comment (` # …`) and quotes.
fn scalar(value: &str) -> &str {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some((quoted, _)) = value.strip_prefix(quote).and_then(|rest| rest.split_once(quote)) {
            return quoted;
        }
    }
    let end = if value.starts_with('#') { Some(0) } else { value.find(" #") };
    value[..end.unwrap_or(value.len())].trim_end()
}

/// `a, "b,c"` of a list on one line: its items, a comma in quotes one's own.
fn items(list: &str) -> Vec<&str> {
    let mut quote = None;
    let comma = |c: char| {
        match quote {
            Some(open) if c == open => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            _ => {}
        }
        c == ',' && quote.is_none()
    };
    list.split(comma).collect()
}

fn icon(value: &str) -> Option<String> {
    let mut all = value.graphemes(true);
    let one = all.next().filter(|one| !one.chars().any(|c| c.is_control() || c.is_whitespace()))?;
    all.next().is_none().then(|| one.to_string())
}

fn link(value: &str) -> Option<NoteLink> {
    let text: String = value.chars().filter(|c| !c.is_control()).collect();
    if text.is_empty() || text.len() > crate::links::MAX_LINK {
        return None;
    }
    let place = match crate::links::target(&text, None) {
        Some(crate::links::Target::Web(url)) => To::Web(url),
        _ => To::Gone,
    };
    Some(NoteLink { text, place })
}

/// What a row says of a project due on day `due`, `today` in days since 1970 too: `due Fri` within the week.
pub fn due_says(due: i64, today: i64) -> (String, Near) {
    let (year, month, day) = civil(due);
    match due - today {
        left @ ..0 => (format!("{}d late", -left), Near::Past),
        0 => ("due today".into(), Near::Week),
        1..=6 => (format!("due {}", weekday_name(due)), Near::Week),
        // Short, beside a title: `15 Jun`, `Jan 2027`.
        _ if year == civil(today).0 => (format!("{day} {}", month_name(month)), Near::Later),
        _ => (format!("{} {year}", month_name(month)), Near::Later),
    }
}

/// `15 Jan 2027`.
pub fn due_day(due: i64) -> String {
    let (year, month, day) = civil(due);
    format!("{day} {} {year}", month_name(month))
}

impl NoteLink {
    /// What its row says: a relative path's last part, a page without its scheme, else as written.
    pub fn label(&self) -> &str {
        match &self.place {
            To::Web(_) => self.text.split_once("://").map_or(self.text.as_str(), |(_, rest)| rest),
            _ if self.text.starts_with("..") => {
                self.text.trim_end_matches('/').rsplit('/').next().unwrap_or(&self.text)
            }
            _ => &self.text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ics::days_from_civil;

    #[test]
    fn a_notes_front_matter_is_read_and_what_cannot_be_is_said() {
        let text = "---\ntags: [a]\nicon: 🛰️ # a satellite\npriority: 1\ndue: \"2027-01-15\"\nlinks:\n  - ~/code/app   # first\n\
                    \x20 - 'https://example.com/spec'\nowner: me\n---\n# App\nlinks:\n- not this\n";
        let front = read(text);
        assert_eq!((front.icon.as_deref(), front.priority), (Some("🛰️"), Some(1)));
        assert_eq!(front.due.map(civil), Some((2027, 1, 15)));
        let links = [
            NoteLink { text: "~/code/app".into(), place: To::Gone },
            NoteLink { text: "https://example.com/spec".into(), place: To::Web("https://example.com/spec".into()) },
        ];
        assert_eq!((front.links, front.unread), (links.to_vec(), vec![]));
        assert_eq!(links.each_ref().map(NoteLink::label), ["~/code/app", "example.com/spec"]);
        assert_eq!(NoteLink { text: "../../resources/a.md".into(), place: To::Gone }.label(), "a.md");
        // One link, or a list, on the key's line; a list at the margin.
        let texts = |text: &str| read(text).links.into_iter().map(|l| l.text).collect::<Vec<_>>();
        assert_eq!(texts("---\nlinks: ~/a\n---\n"), ["~/a"]);
        assert_eq!(texts("---\nlinks: [~/a, ../b.md]\n---\n"), ["~/a", "../b.md"]);
        assert_eq!(texts("---\nlinks:\n- ~/a\n- ~/b\nx: 1\n- c\n---\n"), ["~/a", "~/b"]);
        // Not read: said. Empty: not set yet.
        let bad = read("---\nicon: rocket\npriority: 9\ndue: 2027-02-30\n---\n");
        assert_eq!(bad, Front { unread: vec!["icon", "priority", "due"], ..Front::default() });
        assert_eq!(read("---\nicon:\ndue: # later\n---\n"), Front::default());
        assert_eq!(read("# A\n---\npriority: 1\n---\n"), Front::default());
        assert_eq!(read("---\n# A rule first\npriority: 1\n"), Front::default(), "not closed");
        assert_eq!(read("---\npriority: P2\n---\n").priority, Some(2));
        // A comment or an item not typed yet ends no list; a comma in quotes splits none; one too long is said.
        assert_eq!(texts("---\nlinks:\n  # code\n  - ~/a\n  -\n\n  - ~/b\n---\n"), ["~/a", "~/b"]);
        assert_eq!(texts("---\nlinks: [\"https://example.com/a,b\", ~/c]\n---\n"), ["https://example.com/a,b", "~/c"]);
        let long = read(&format!("---\nlinks:\n  - ~/a\n  - {}\n---\n", "a".repeat(3_000)));
        assert_eq!((long.links.len(), long.unread), (1, vec!["links"]));
    }

    #[test]
    fn a_due_date_is_said_by_how_near_it_is() {
        // Mon 28 Dec 2026.
        let today = days_from_civil(2026, 12, 28);
        let says = |left: i64| due_says(today + left, today);
        assert_eq!(says(-3), ("3d late".into(), Near::Past));
        assert_eq!(says(0), ("due today".into(), Near::Week));
        assert_eq!(says(3), ("due Thu".into(), Near::Week));
        assert_eq!(says(18), ("Jan 2027".into(), Near::Later));
        let june = days_from_civil(2026, 6, 1);
        assert_eq!(due_says(june + 20, june).0, "21 Jun");
        assert_eq!(due_day(today), "28 Dec 2026");
    }
}
