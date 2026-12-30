//! The front matter of a project's note (`docs/ai/beyond-repos/plan.md`, "Front matter and links"): its icon,
//! priority, due date and links. Read, and one of them set from its row's menu, the rest of the note byte for byte
//! as it was; other keys, and values that cannot be read, change nothing.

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

/// What a row's menu types: the field over its title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Icon,
    Due,
    /// One more of `links`.
    Link,
}

impl Key {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Key::Icon => "icon",
            Key::Due => "due",
            Key::Link => "links",
        }
    }

    /// What is being typed, before its field.
    pub fn label(self) -> &'static str {
        match self {
            Key::Icon => "Icon",
            Key::Due => "Due",
            Key::Link => "Link",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Key::Icon => "One emoji",
            Key::Due => "2027-01-15, fri, tomorrow",
            Key::Link => "~/code/app, a file or https://…",
        }
    }

    /// `text` as typed on day `today`, or why not. Nothing typed: the icon or date goes.
    pub(crate) fn typed(self, text: &str, today: i64) -> Result<Set, &'static str> {
        let text = text.trim();
        match self {
            Key::Icon if text.is_empty() => Ok(Set::Icon(None)),
            Key::Icon => icon(text).map(|one| Set::Icon(Some(one))).ok_or("One character: an emoji, say"),
            Key::Due if text.is_empty() => Ok(Set::Due(None)),
            Key::Due => {
                day_typed(text, today).map(|day| Set::Due(Some(day))).ok_or("A date: 2027-01-15, fri, tomorrow")
            }
            Key::Link => link(text).map(|link| Set::Link(link.text)).ok_or("A path or an address"),
        }
    }
}

/// `2027-01-15`, `today`, `tomorrow`, or a weekday (`fri`, `Friday`): the next one, never today.
fn day_typed(text: &str, today: i64) -> Option<i64> {
    let word = text.to_lowercase();
    let named = |day: &i64| {
        // Day 0 was a Thursday.
        let days = ["thursday", "friday", "saturday", "sunday", "monday", "tuesday", "wednesday"];
        let name = days[day.rem_euclid(7) as usize];
        word == name || word == name[..3]
    };
    match word.as_str() {
        "today" => Some(today),
        "tomorrow" => Some(today + 1),
        _ => date_day(text).or_else(|| (today + 1..=today + 7).find(named)),
    }
}

/// A key of a note's front matter as the row's menu sets it; none: its lines go.
#[derive(Clone, Debug, PartialEq)]
pub enum Set {
    Icon(Option<String>),
    Priority(Option<u8>),
    Due(Option<i64>),
    /// One more link, last.
    Link(String),
}

/// Why a note is left as it is: its front matter says it in a way only its writer knows.
const BY_HAND: &str = "Its front matter is written another way: set it in the note";

impl Set {
    fn key(&self) -> &'static str {
        match self {
            Set::Icon(_) => "icon",
            Set::Priority(_) => "priority",
            Set::Due(_) => "due",
            Set::Link(_) => "links",
        }
    }

    /// `text` with this set, or why it is left as it is. Only the key's own lines change: a note without front matter
    /// gets some, one whose last key goes loses it.
    pub fn apply(&self, text: &str) -> Result<String, &'static str> {
        // A byte order mark hides the first `---`: a second block would go before it.
        if text.starts_with('\u{feff}') {
            return Err(BY_HAND);
        }
        let mut front = read(text);
        // What could not be read is written over; an item of the links that could not stays.
        if !matches!(self, Set::Link(_)) {
            front.unread.retain(|key| *key != self.key());
        }
        let value = match self {
            Set::Icon(icon) => {
                front.icon = icon.clone();
                icon.as_deref().and_then(quoted)
            }
            Set::Priority(priority) => {
                front.priority = *priority;
                priority.map(|priority| priority.to_string())
            }
            Set::Due(due) => {
                front.due = *due;
                due.map(iso)
            }
            Set::Link(link) => {
                if front.links.iter().any(|kept| kept.text == *link) {
                    return Ok(text.into());
                }
                if front.links.len() >= MAX_LINKS {
                    return Err("A project has 20 links at most");
                }
                front.links.extend(self::link(link));
                quoted(link)
            }
        };
        let after = self.lines(text, value).ok_or(BY_HAND)?;
        // Read back: what it says is what was asked, and nothing else of it changed.
        if read(&after) == front { Ok(after) } else { Err(BY_HAND) }
    }

    /// `text` with its key's lines as `value`. None: that value goes on over lines a reader of one line would leave behind.
    fn lines(&self, text: &str, value: Option<String>) -> Option<String> {
        let first = text.split_inclusive('\n').next().unwrap_or_default();
        let end = if first.ends_with("\r\n") { "\r\n" } else { "\n" };
        let new = |value: &str| match self {
            Set::Link(_) => format!("links:{end}  - {value}{end}"),
            _ => format!("{}: {value}{end}", self.key()),
        };
        let Some(block) = block(text) else {
            return Some(value.map_or(text.into(), |value| format!("---{end}{}---{end}{text}", new(&value))));
        };
        let (mut out, mut put, mut at) = (String::new(), value, block.start);
        while at < block.end {
            let line = text[at..].split_inclusive('\n').next().unwrap_or_default();
            at += line.len();
            if line.split_once(':').is_none_or(|(key, _)| key != self.key()) {
                out.push_str(line);
                continue;
            }
            let under = &text[at..block.end];
            if !matches!(self, Set::Link(_)) {
                if under.lines().next().is_some_and(|line| goes_on(line) || line.starts_with("- ")) {
                    return None;
                }
                // Of two, the first is set and the other goes. Its comment stays.
                if let Some(value) = put.take() {
                    out.push_str(&format!("{}: {value}{}{end}", self.key(), comment(line)));
                }
                continue;
            }
            // The list's own lines, as they are; one on the key's line, an item a line.
            let (mut last, mut len, mut dash) = (0, 0, "  - ");
            for item in under.split_inclusive('\n') {
                let bare = item.trim();
                if let Some(at) = item.find("- ").filter(|at| item[..*at].trim().is_empty()) {
                    (last, dash) = (len + item.len(), &item[..at + 2]);
                } else if goes_on(item) {
                    return None;
                } else if !(bare.is_empty() || bare == "-" || bare.starts_with('#')) {
                    break;
                }
                len += item.len();
            }
            let Some(value) = put.take() else {
                out.push_str(line);
                continue;
            };
            let own = line.split_once(':').map_or("", |(_, own)| own.trim());
            let own = &own[..own.len() - comment(line).trim_start().len()].trim_end();
            if own.is_empty() {
                out.push_str(line);
            } else {
                let list = own.strip_prefix('[').and_then(|list| list.strip_suffix(']'));
                out.push_str(&format!("links:{}{end}", comment(line)));
                for item in list.map_or(vec![*own], items).iter().map(|item| item.trim()).filter(|i| !i.is_empty()) {
                    out.push_str(&format!("{dash}{item}{end}"));
                }
            }
            out.push_str(&under[..last]);
            out.push_str(&format!("{dash}{value}{end}"));
            at += last;
        }
        if let Some(value) = put {
            out.push_str(&new(&value));
        }
        // Its last key gone: the block too.
        if out.is_empty() && !block.is_empty() {
            let rest = &text[block.end..];
            return Some(rest[rest.find('\n').map_or(rest.len(), |at| at + 1)..].into());
        }
        Some(format!("{}{out}{}", &text[..block.start], &text[block.end..]))
    }
}

/// `line` goes on the value above it: indented, and more than a comment.
fn goes_on(line: &str) -> bool {
    line.starts_with([' ', '\t']) && !line.trim().is_empty() && !line.trim_start().starts_with('#')
}

/// The bytes of `text`'s front matter, its `---` lines left out: what `read` reads.
fn block(text: &str) -> Option<std::ops::Range<usize>> {
    let mut lines = text.split_inclusive('\n');
    let first = lines.next().filter(|line| line.trim_end() == "---")?;
    let mut at = first.len();
    for line in lines {
        if line.trim_end() == "---" {
            return Some(first.len()..at);
        }
        at += line.len();
    }
    None
}

/// The comment after the value on `line`, its space before it: ` # 1 to 3`.
fn comment(line: &str) -> &str {
    let line = line.trim_end();
    let Some((key, value)) = line.split_once(':') else { return "" };
    let quoted = value.trim_start().chars().next().filter(|c| ['"', '\''].contains(c));
    // Past a quoted value: a ` #` in it is its own.
    let from = quoted.and_then(|quote| {
        let open = value.find(quote)? + 1;
        Some(open + value[open..].find(quote)? + 1)
    });
    let from = key.len() + 1 + from.unwrap_or(0);
    let Some(at) = line[from..].find(" #").map(|at| from + at) else { return "" };
    &line[line[..at].trim_end().len().max(from)..]
}

/// `value` as YAML reads it back: in quotes if it would be read as anything else. None: it has both quotes.
fn quoted(value: &str) -> Option<String> {
    let odd = value.starts_with(|c: char| c.is_ascii_punctuation() && !"~./".contains(c));
    if !(odd || value.contains(" #") || value.contains(": ") || value.ends_with(':')) {
        return Some(value.into());
    }
    ['"', '\''].into_iter().find(|quote| !value.contains(*quote)).map(|quote| format!("{quote}{value}{quote}"))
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
    let Some(range) = block(text) else { return Front::default() };
    let block: Vec<&str> = text[range].lines().map(str::trim_end).collect();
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

/// `2027-01-15`, as a note has it.
pub(crate) fn iso(due: i64) -> String {
    let (year, month, day) = civil(due);
    format!("{year:04}-{month:02}-{day:02}")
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
    fn one_key_is_set_and_the_rest_stays_byte_for_byte() {
        let text = "---\ntags: [a]\npriority: 1   # 1 to 3\nlinks:  # code\n- ~/a\n# next\n- ~/b\n\nowner: me\n---\n# App\ndue: no\n";
        let set = |set: Set, text: &str| set.apply(text);
        let to = |a: &str, b: &str| Ok(text.replacen(a, b, 1));
        assert_eq!(set(Set::Priority(Some(3)), text), to("priority: 1 ", "priority: 3 "));
        assert_eq!(set(Set::Priority(None), text), to("priority: 1   # 1 to 3\n", ""));
        assert_eq!(set(Set::Link("~/c".into()), text), to("- ~/b\n", "- ~/b\n- ~/c\n"));
        assert_eq!(set(Set::Link("~/b".into()), text), Ok(text.into()), "listed already");
        let day = days_from_civil(2027, 1, 5);
        assert_eq!(set(Set::Due(Some(day)), text), to("owner: me\n", "owner: me\ndue: 2027-01-05\n"));
        assert_eq!(set(Set::Due(None), text), Ok(text.into()));
        // None yet: some made. Its last key gone: none left. A rule at the top is no front matter.
        assert_eq!(set(Set::Icon(Some("🛰️".into())), "# A\n").as_deref(), Ok("---\nicon: 🛰️\n---\n# A\n"));
        assert_eq!(set(Set::Icon(None), "---\nicon: 🛰️\n---\n# A\n").as_deref(), Ok("# A\n"));
        assert_eq!(set(Set::Priority(Some(1)), "---\n# A\n").as_deref(), Ok("---\npriority: 1\n---\n---\n# A\n"));
        assert_eq!(set(Set::Link("~/a".into()), "").as_deref(), Ok("---\nlinks:\n  - ~/a\n---\n"));
        // Links on the key's line, and none under it yet.
        let links = |was: &str| set(Set::Link("~/c".into()), &format!("---\n{was}\nx: 1\n---\n"));
        let now = |now: &str| Ok(format!("---\n{now}\nx: 1\n---\n"));
        assert_eq!(links("links: [~/a, \"b,c\"] # d"), now("links: # d\n  - ~/a\n  - \"b,c\"\n  - ~/c"));
        assert_eq!(links("links: ~/a"), now("links:\n  - ~/a\n  - ~/c"));
        assert_eq!(links("links:"), now("links:\n  - ~/c"));
        // Said twice: once. Not read: written over. Windows' line ends stay.
        assert_eq!(
            set(Set::Priority(Some(2)), "---\npriority: 9\npriority: 1\n---\n").as_deref(),
            Ok("---\npriority: 2\n---\n")
        );
        assert_eq!(
            set(Set::Priority(Some(2)), "---\r\na: b\r\n---\r\n").as_deref(),
            Ok("---\r\na: b\r\npriority: 2\r\n---\r\n")
        );
        // What would read back as anything else is quoted, or refused.
        assert_eq!(set(Set::Icon(Some("#".into())), "").as_deref(), Ok("---\nicon: \"#\"\n---\n"));
        assert_eq!(set(Set::Link("~/a #1".into()), "").as_deref(), Ok("---\nlinks:\n  - \"~/a #1\"\n---\n"));
        assert_eq!(set(Set::Link("~/c".into()), "---\nlinks: [~/a,\n  ~/b]\n---\n"), Err(BY_HAND));
        // A value over more than its line, or a byte order mark before the first: left as it is.
        let due = Set::Due(Some(day));
        for (set, text) in [
            (Set::Priority(Some(2)), "---\npriority:\n  - 1\nowner: me\n---\n"),
            (Set::Priority(Some(2)), "---\npriority:\n- 1\n---\n"),
            (Set::Due(None), "---\nowner: me\ndue:\n  2027-01-15\n---\n"),
            (due.clone(), "---\ndue: |\n  2027-01-15\n---\n"),
            (Set::Link("~/c".into()), "---\nlinks:\n  - name: spec\n    url: https://x\n---\n"),
            (due, "\u{feff}---\nowner: me\n---\n"),
        ] {
            assert_eq!(set.apply(text), Err(BY_HAND), "{text:?}");
        }
        let full = format!("---\nlinks:\n{}---\n", "- ~/a\n".repeat(MAX_LINKS));
        assert!(set(Set::Link("~/c".into()), &full).is_err());
    }

    #[test]
    fn a_date_is_typed_as_it_is_said() {
        // Mon 28 Dec 2026.
        let today = days_from_civil(2026, 12, 28);
        let day = |text: &str| Key::Due.typed(text, today);
        for (text, left) in [("2027-01-15", 18), ("today", 0), (" Tomorrow", 1), ("fri", 4), ("Friday", 4), ("mon", 7)]
        {
            assert_eq!(day(text), Ok(Set::Due(Some(today + left))), "{text}");
        }
        assert_eq!(day(""), Ok(Set::Due(None)));
        assert!(day("soon").is_err() && day("f").is_err() && day("2027-02-30").is_err());
        assert_eq!(Key::Icon.typed("🛰️", 0), Ok(Set::Icon(Some("🛰️".into()))));
        assert!(Key::Icon.typed("rocket", 0).is_err() && Key::Link.typed(" ", 0).is_err());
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
