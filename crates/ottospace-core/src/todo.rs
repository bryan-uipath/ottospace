//! The to-do list of the Projects section (`docs/ai/projects.md`): the checkboxes of one Markdown note of the
//! notes folder, `todo.md` or the one `todo_note` names. The note is the list: nothing else keeps it.

use std::collections::BTreeSet;

use crate::ics::{civil, days_from_civil, weekday};
use crate::projects::{heading, plain_lines};

/// The note with no `todo_note` set.
pub const DEFAULT: &str = "todo.md";
/// The most items listed, and the longest one typed, in characters.
pub const MAX_TODOS: usize = 500;
pub const MAX_WORDS: usize = 500;
/// The item is not where the list read it.
const MOVED: &str = "that to-do changed in the note: look again";

/// A checkbox of the note, as last read.
#[derive(Clone, Debug, PartialEq)]
pub struct Todo {
    /// Its line in the note, from 0.
    pub line: usize,
    /// The user's: never in the state.
    pub words: String,
    pub done: bool,
    /// The heading it is under. None: no heading, or the to-do heading itself.
    pub head: Option<String>,
}

/// A change to the note, the rest of it as it was.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// The item `words`, read at `line`, is now `done` or not.
    Tick { line: usize, words: String, done: bool },
    /// A new item under the to-do heading.
    Add { words: String },
}

/// The list, as last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Todos {
    /// The note's path, there yet or not. None: not read yet, or `todo_note` names none.
    pub note: Option<String>,
    pub listed: Vec<Todo>,
    /// Headings the user folded or unfolded: a backlog starts folded, the others open.
    pub turned: BTreeSet<String>,
    /// The items ticked since the section opened: they stay, to untick.
    pub ticked: BTreeSet<(Option<String>, String)>,
}

impl Todos {
    /// The items on show by heading, in the note's order; those under none first. Open ones, and those just ticked.
    pub fn groups(&self) -> Vec<(Option<&str>, Vec<&Todo>)> {
        let mut groups: Vec<(Option<&str>, Vec<&Todo>)> = Vec::new();
        let shown = |todo: &&Todo| !todo.done || self.ticked.contains(&(todo.head.clone(), todo.words.clone()));
        for todo in self.listed.iter().filter(shown) {
            let head = todo.head.as_deref();
            match groups.iter_mut().find(|(of, _)| *of == head) {
                Some((_, todos)) => todos.push(todo),
                None => groups.push((head, vec![todo])),
            }
        }
        groups.sort_by_key(|(head, _)| head.is_some());
        groups
    }

    pub fn is_folded(&self, head: &str) -> bool {
        let words = head.to_lowercase();
        self.turned.contains(head) != ["backlog", "someday", "done"].iter().any(|later| words.contains(later))
    }

    pub fn fold(&mut self, head: String) {
        if !self.turned.remove(&head) {
            self.turned.insert(head);
        }
    }

    /// How many are open, folded or not.
    pub fn open(&self) -> usize {
        self.listed.iter().filter(|todo| !todo.done).count()
    }
}

/// The note `pattern` names on `day` (days since 1970), from the notes folder: `weekly/{year}-w{week}.md` →
/// `weekly/2026-w53.md`. A pattern with `{week}` has that ISO week's year. `Err`: what is wrong with it.
pub fn note_on(pattern: &str, day: i64) -> Result<String, &'static str> {
    let thursday = day - weekday(day) + 3;
    let of_week = civil(thursday).0;
    let week = (thursday - days_from_civil(of_week, 1, 1)) / 7 + 1;
    let year = if pattern.contains("{week}") { of_week } else { civil(day).0 };
    let note = pattern
        .trim()
        .replace("{year}", &format!("{year:04}"))
        .replace("{week}", &format!("{week:02}"))
        .replace("{date}", &crate::note_front::iso(day));
    if note.contains(['{', '}']) {
        return Err("todo_note: only {year}, {week} and {date} stand for something");
    }
    if note.split('/').any(|part| part.is_empty() || part.starts_with('.')) {
        return Err("todo_note is a path inside your notes folder");
    }
    if crate::projects::md_stem(&note).is_none_or(|stem| stem.is_empty() || stem.ends_with('/')) {
        return Err("todo_note is a Markdown file: its name ends in .md");
    }
    Ok(note)
}

/// The note's checkboxes, at most `MAX_TODOS`: `- [ ] words`, `* [x] words`, `1. [ ] words`, indented or not.
/// Not in front matter or a code block.
pub fn read(text: &str) -> Vec<Todo> {
    let mut head = None;
    let item = |(line, words): (usize, &str)| {
        if let Some(title) = heading(words.trim_start()) {
            head = Some(title.to_string()).filter(|title| !title.is_empty() && !is_todo(title));
        }
        let (_, done, words) = checkbox(words)?;
        Some(Todo { line, words, done, head: head.clone() })
    };
    plain_lines(text).filter_map(item).take(MAX_TODOS).collect()
}

/// A heading that is the list's own: `To do`, `TODO`, `To-dos`.
fn is_todo(title: &str) -> bool {
    let plain: String = title.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    plain == "todo" || plain == "todos"
}

/// `line`'s checkbox: where the character between its brackets is, whether it is ticked, and its words.
fn checkbox(line: &str) -> Option<(usize, bool, String)> {
    let item = line.trim_start();
    let digits = item.chars().take_while(char::is_ascii_digit).count();
    let after = match digits {
        0 => item.strip_prefix(['-', '*', '+'])?,
        1..=9 => item[digits..].strip_prefix(['.', ')'])?,
        _ => return None,
    };
    let rest = after.trim_start_matches([' ', '\t']).strip_prefix('[').filter(|_| after.starts_with([' ', '\t']))?;
    let done = match rest.chars().next()? {
        ' ' => false,
        'x' | 'X' => true,
        _ => return None,
    };
    let words = rest[1..].strip_prefix(']').filter(|words| words.starts_with([' ', '\t']))?;
    let words: String = words.trim().chars().filter(|c| !c.is_control()).collect();
    (!words.is_empty()).then(|| (line.len() - rest.len(), done, words))
}

impl Change {
    /// `text` with the change made. `Err`: why not.
    pub fn apply(&self, text: &str) -> Result<String, &'static str> {
        match self {
            Change::Tick { line, words, done } => tick(text, *line, words, *done),
            Change::Add { words } => Ok(add(text, words)),
        }
    }
}

fn tick(text: &str, line: usize, words: &str, done: bool) -> Result<String, &'static str> {
    let same = |(_, line): &(usize, &str)| checkbox(line).is_some_and(|(_, _, of)| of == words);
    let (at, found) = match plain_lines(text).filter(same).find(|(at, _)| *at == line) {
        Some(found) => found,
        // Moved by lines put in over it: it is still the only one of those words.
        None => {
            let mut all = plain_lines(text).filter(same);
            all.next().filter(|_| all.next().is_none()).ok_or(MOVED)?
        }
    };
    let (mark, was, _) = checkbox(found).ok_or(MOVED)?;
    let mut text = text.to_string();
    if was != done {
        let start: usize = text.split_inclusive('\n').take(at).map(str::len).sum();
        text.replace_range(start + mark..start + mark + 1, if done { "x" } else { " " });
    }
    Ok(text)
}

/// After the last line under the to-do heading; a note with none gets one at its end.
fn add(text: &str, words: &str) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let item = format!("- [ ] {}{eol}", words.split_whitespace().collect::<Vec<_>>().join(" "));
    if text.trim().is_empty() {
        return format!("# To do{eol}{eol}{item}");
    }
    let heads: Vec<(usize, &str)> =
        plain_lines(text).filter_map(|(at, line)| Some((at, heading(line.trim_start())?))).collect();
    let own = heads.iter().position(|(_, title)| is_todo(title));
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let (from, to) = match own {
        Some(own) => (heads[own].0, heads.get(own + 1).map_or(lines.len(), |(at, _)| *at)),
        None => (0, lines.len()),
    };
    // Its section's last line with words: the heading, at least.
    let last = (from..to).rev().find(|at| !lines[*at].trim().is_empty()).unwrap_or(from);
    let mut out: String = lines[..=last].concat();
    if !out.ends_with('\n') {
        out.push_str(eol);
    }
    if own.is_none() {
        out.push_str(&format!("{eol}## To do{eol}"));
    }
    // Right after a list's line, else a line apart.
    if own.is_none() || checkbox(lines[last]).is_none() {
        out.push_str(eol);
    }
    out.push_str(&item);
    out.push_str(&lines[last + 1..].concat());
    out
}

impl crate::model::Model {
    /// The to-do rows of list mode: its heading, then each item, a heading of the note over those under it.
    pub(crate) fn todo_list_rows(&self) -> Vec<crate::list::ListRow> {
        use crate::list::ListRow;
        let todos = &self.projects.todos;
        let groups = todos.groups();
        if groups.is_empty() {
            return Vec::new();
        }
        let mut rows = vec![ListRow::ProjectGroup(crate::projects::Group::Todo)];
        if self.projects.is_folded(crate::projects::Group::Todo) {
            return rows;
        }
        for (head, items) in groups {
            rows.extend(head.map(|head| ListRow::TodoHead(head.to_string())));
            if head.is_none_or(|head| !todos.is_folded(head)) {
                rows.extend(items.into_iter().map(|todo| ListRow::Todo(todo.line)));
            }
        }
        rows
    }

    /// The box of the item at `line`: ticked in the note, or unticked.
    pub(crate) fn todo_tick(&mut self, line: usize, effects: &mut Vec<crate::Effect>) {
        let Some(note) = self.todo_note(effects) else { return };
        let todos = &mut self.projects.todos;
        let Some(todo) = todos.listed.iter_mut().find(|todo| todo.line == line) else { return };
        todo.done = !todo.done;
        if todo.done {
            todos.ticked.insert((todo.head.clone(), todo.words.clone()));
        }
        let change = Change::Tick { line, words: todo.words.clone(), done: todo.done };
        effects.push(crate::Effect::TodoWrite { note, change });
    }

    /// ↵ on a new item: written, and the field waits for the next. An empty one ends it.
    pub(crate) fn todo_submit(&mut self, typed: &str, effects: &mut Vec<crate::Effect>) {
        let words = typed.trim().to_string();
        if words.is_empty() {
            self.mark_input = None;
            return;
        }
        let Some(note) = self.todo_note(effects) else { return };
        self.projects.turned.remove(&crate::projects::Group::Todo);
        self.mark_input = Some(crate::marks::MarkInput::Todo { text: crate::edit::Field::new("", MAX_WORDS) });
        effects.push(crate::Effect::TodoWrite { note, change: Change::Add { words } });
    }

    /// The note, if it may be written now; else it says why not.
    fn todo_note(&self, effects: &mut Vec<crate::Effect>) -> Option<String> {
        let note = self.projects.todos.note.clone();
        let why = match &note {
            Some(note) => self.note_unsaved(note),
            None => Some("Your to-do note could not be read"),
        };
        effects.extend(why.map(|why| crate::Effect::Notice { text: why.into() }));
        note.filter(|_| why.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::ListRow;
    use crate::model::{Action, Effect, Model, Origin};
    use crate::projects::{Add, Group};

    const NOTE: &str = "---\nowner: me\n---\n- [ ] loose\n# Sync\nwords\n- [ ] ship it\n  * [x] test it\n1. [ ] tell them\n\
                        ```\n- [ ] code\n```\n- [] no\n- [ ]\n## Backlog\n+ [ ] later\n# To do\n\n- [ ] call\n\n## Notes\nx\n";

    fn change(words: &str, line: usize, done: bool) -> Change {
        Change::Tick { line, words: words.into(), done }
    }

    #[test]
    fn a_notes_checkboxes_are_read_under_their_headings() {
        let got: Vec<_> = read(NOTE).into_iter().map(|t| (t.line, t.words, t.done, t.head)).collect();
        let row = |line, words: &str, done, head: Option<&str>| (line, words.to_string(), done, head.map(String::from));
        assert_eq!(
            got,
            [
                row(3, "loose", false, None),
                row(6, "ship it", false, Some("Sync")),
                row(7, "test it", true, Some("Sync")),
                row(8, "tell them", false, Some("Sync")),
                row(15, "later", false, Some("Backlog")),
                row(18, "call", false, None),
            ]
        );
        assert_eq!(read(&"- [ ] a\n".repeat(MAX_TODOS + 9)).len(), MAX_TODOS);
    }

    #[test]
    fn a_tick_changes_one_character() {
        let ticked = change("ship it", 6, true).apply(NOTE).unwrap();
        assert_eq!(ticked, NOTE.replace("[ ] ship it", "[x] ship it"));
        assert_eq!(change("ship it", 6, false).apply(&ticked).unwrap(), NOTE);
        assert_eq!(change("ship it", 6, false).apply(NOTE).unwrap(), NOTE);
        // Lines put in over it, and line ends kept.
        let moved = format!("new\r\nlines\r\n{}", "- [ ] é one\r\n- [ ] two\r\n");
        assert_eq!(change("two", 1, true).apply(&moved).unwrap(), moved.replace("[ ] two", "[x] two"));
        // Reworded, or one of two alike: never a guess.
        assert!(change("ship", 6, true).apply(NOTE).is_err());
        assert!(change("a", 5, true).apply("- [ ] a\n- [ ] a\n").is_err());
        assert_eq!(change("a", 1, true).apply("- [ ] a\n- [ ] a").unwrap(), "- [ ] a\n- [x] a");
    }

    #[test]
    fn an_item_is_added_under_the_to_do_heading() {
        let add = |text: &str| Change::Add { words: " new \n one".into() }.apply(text).unwrap();
        assert_eq!(add(""), "# To do\n\n- [ ] new one\n");
        assert_eq!(add(NOTE), NOTE.replace("- [ ] call\n", "- [ ] call\n- [ ] new one\n"));
        assert_eq!(add("# Week\nwords"), "# Week\nwords\n\n## To do\n\n- [ ] new one\n");
        assert_eq!(add("# TODO\n# Next\n"), "# TODO\n\n- [ ] new one\n# Next\n");
        assert_eq!(add("# To-do\r\n\r\n- [ ] a"), "# To-do\r\n\r\n- [ ] a\r\n- [ ] new one\r\n");
        assert_eq!(read(&add("# Week\n- [ ] a\n")).last().map(|t| t.head.clone()), Some(None));
    }

    #[test]
    fn a_dated_note_is_named_by_its_day() {
        let week = "weekly/{year}-w{week}.md";
        let on = |pattern: &str, y, m, d| note_on(pattern, days_from_civil(y, m, d)).unwrap();
        assert_eq!(on(week, 2026, 12, 27), "weekly/2026-w52.md");
        // The ISO week's year: 1 January 2027 is in 2026's last.
        assert_eq!(on(week, 2026, 12, 28), "weekly/2026-w53.md");
        assert_eq!(on(week, 2027, 1, 1), "weekly/2026-w53.md");
        assert_eq!(on(week, 2027, 1, 4), "weekly/2027-w01.md");
        assert_eq!(on("daily/{year}/{date}.md", 2027, 1, 1), "daily/2027/2027-01-01.md");
        assert_eq!(on(DEFAULT, 2027, 1, 1), DEFAULT);
        for wrong in ["", "a.txt", "../a.md", "/a.md", "a/../b.md", "{day}.md", "a/.md", ".git/a.md", "a//b.md"] {
            assert!(note_on(wrong, 0).is_err(), "{wrong}");
        }
    }

    /// A model with the section open on `NOTE`'s items.
    fn model() -> Model {
        let mut m = Model::default();
        m.update(Action::SetProjects { on: true, listed: vec![], areas: vec![], ideas: None }.sent_by(Origin::System));
        m.update(Action::SetTodos { note: Some("/n/todo.md".into()), listed: read(NOTE) }.sent_by(Origin::System));
        m.update(Action::ToggleSection { section: crate::Section::Projects });
        m
    }

    #[test]
    fn the_list_leads_the_section_and_a_tick_stays_until_it_closes() {
        let mut m = model();
        let head = |head: &str| ListRow::TodoHead(head.into());
        let group = ListRow::ProjectGroup(Group::Todo);
        let rows = [
            group.clone(),
            ListRow::Todo(3),
            ListRow::Todo(18),
            head("Sync"),
            ListRow::Todo(6),
            ListRow::Todo(8),
            head("Backlog"),
        ];
        assert_eq!(m.list_rows(), rows);
        m.update(Action::TodoFold { head: "Backlog".into() });
        assert_eq!(m.list_rows().last(), Some(&ListRow::Todo(15)));
        // Ticked: written, and it stays to untick, a read of the note later too.
        let wrote = |done| Effect::TodoWrite { note: "/n/todo.md".into(), change: change("ship it", 6, done) };
        assert_eq!(m.update(Action::TodoTick { line: 6 }), [wrote(true)]);
        let now = change("ship it", 6, true).apply(NOTE).unwrap();
        m.update(Action::SetTodos { note: Some("/n/todo.md".into()), listed: read(&now) }.sent_by(Origin::System));
        assert!(m.list_rows().contains(&ListRow::Todo(6)));
        assert_eq!(m.update(Action::TodoTick { line: 6 }), [wrote(false)]);
        m.update(Action::TodoTick { line: 6 });
        for _ in 0..2 {
            m.update(Action::ToggleSection { section: crate::Section::Projects });
        }
        assert!(!m.list_rows().contains(&ListRow::Todo(6)), "done, and gone at the next opening");
        m.update(Action::ProjectGroupFold { group: Group::Todo });
        assert_eq!(m.list_rows(), [group]);
        // The list is the user's.
        assert_eq!(m.update(Action::TodoTick { line: 8 }.sent_by(Origin::Socket)), []);
    }

    #[test]
    fn items_are_typed_one_after_another() {
        let mut m = model();
        m.update(Action::ProjectGroupFold { group: Group::Todo });
        m.update(Action::ProjectAdd { add: Add::Todo });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("buy milk".into()) });
        let wrote = Effect::TodoWrite { note: "/n/todo.md".into(), change: Change::Add { words: "buy milk".into() } };
        assert_eq!(m.update(Action::MarkSubmit), [wrote]);
        assert!(!m.projects.is_folded(Group::Todo));
        assert_eq!(m.mark_input.as_ref().and_then(|input| input.text()).map(|text| text.text()), Some(""));
        m.update(Action::MarkSubmit);
        assert_eq!(m.mark_input, None);
        // No note to write: said, and the words stay.
        m.update(Action::SetTodos { note: None, listed: vec![] }.sent_by(Origin::System));
        m.update(Action::ProjectAdd { add: Add::Todo });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("x".into()) });
        assert!(matches!(m.update(Action::MarkSubmit)[..], [Effect::Notice { .. }]));
        assert!(m.mark_input.is_some());
    }
}
