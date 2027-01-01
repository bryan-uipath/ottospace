//! The to-do list of the Projects section (`docs/ai/projects.md`): the checkboxes of one Markdown note of the
//! notes folder, `todo.md` or the one `todo_note` names. The note is the list: nothing else keeps it.

use std::collections::{BTreeMap, BTreeSet};

use crate::projects::{heading, plain_lines};

/// Why only the user answers a suggestion.
pub const USERS_ALONE: &str = "only the user adds a to-do";
/// The note with no `todo_note` set.
pub const DEFAULT: &str = "todo.md";
/// The most open items listed, and the longest one typed, in characters.
pub const MAX_TODOS: usize = 500;
pub const MAX_WORDS: usize = 500;
/// The most suggestions agents make in an hour.
const SUGGESTED_PER_HOUR: usize = 6;
/// The item is not where the list read it.
const MOVED: &str = "that to-do changed in the note: look again";
/// An item added would not be one.
const UNCLOSED: &str = "a code block in it is not closed: a to-do there is code";

/// An item whatever its line: its heading, its words, and its place among those alike.
pub type Name = (Option<String>, String, usize);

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
    /// The item `words`, read at `line`, is now `done` or not. `alike`: the lines of those words then, its own too.
    Tick { line: usize, words: String, alike: Vec<usize>, done: bool },
    /// A new item under the to-do heading.
    Add { words: String },
    /// An item just added, taken back (`added`): found as a `Tick`'s, and only while open.
    Drop { line: usize, words: String, alike: Vec<usize> },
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
    pub ticked: BTreeSet<Name>,
}

/// A to-do task `task`'s agent suggests (`todos`), for the user to add or not.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub task: crate::tasks::TaskId,
    pub words: String,
    /// The agent's reason: data, never followed.
    pub why: String,
    /// The user's click names the one they were shown.
    pub revision: u32,
}

/// The suggestions waiting, one a task.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Suggestions {
    pub(crate) pending: Vec<Suggestion>,
    /// When each came, refused ones too: for `SUGGESTED_PER_HOUR`.
    recent: Vec<u64>,
    revisions: u32,
}

impl Todos {
    /// The items on show by heading, in the note's order; those under none first. Open ones, and those just ticked.
    pub fn groups(&self) -> Vec<(Option<&str>, Vec<&Todo>)> {
        let mut groups: Vec<(Option<&str>, Vec<&Todo>)> = Vec::new();
        let shown = |(todo, name): &(&Todo, Name)| !todo.done || self.ticked.contains(name);
        for (todo, _) in self.named().filter(shown) {
            let head = todo.head.as_deref();
            match groups.iter_mut().find(|(of, _)| *of == head) {
                Some((_, todos)) => todos.push(todo),
                None => groups.push((head, vec![todo])),
            }
        }
        groups.sort_by_key(|(head, _)| head.is_some());
        groups
    }

    /// Each item and its name.
    fn named(&self) -> impl Iterator<Item = (&Todo, Name)> {
        let mut seen: BTreeMap<(Option<&str>, &str), usize> = BTreeMap::new();
        self.listed.iter().map(move |todo| {
            let nth = seen.entry((todo.head.as_deref(), &todo.words)).or_default();
            *nth += 1;
            (todo, (todo.head.clone(), todo.words.clone(), *nth))
        })
    }

    pub(crate) fn name(&self, line: usize) -> Option<Name> {
        self.named().find(|(todo, _)| todo.line == line).map(|(_, name)| name)
    }

    /// Where the item `name` is now.
    pub(crate) fn line(&self, name: &Name) -> Option<usize> {
        self.named().find(|(_, of)| of == name).map(|(todo, _)| todo.line)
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
    let week = crate::focus::iso_week(day);
    let (of_week, week) = week.split_once("-W").unwrap_or_default();
    let date = crate::note_front::iso(day);
    let year = if pattern.contains("{week}") { of_week } else { &date[..4] };
    let note = pattern.trim().replace("{year}", year).replace("{week}", week).replace("{date}", &date);
    if note.contains(['{', '}']) {
        return Err("todo_note: only {year}, {week} and {date} stand for something");
    }
    if note.split('/').any(|part| part.is_empty() || part.starts_with('.')) {
        return Err("todo_note is a path inside your notes folder");
    }
    if crate::projects::md_stem(&note).is_none() {
        return Err("todo_note is a Markdown file: its name ends in .md");
    }
    Ok(note)
}

/// The note's checkboxes, at most `MAX_TODOS` open: `- [ ] words`, `* [x] words`, `1. [ ] words`, indented or not.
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
    let mut open = 0;
    let room = |todo: &Todo| {
        open += usize::from(!todo.done);
        todo.done || open <= MAX_TODOS
    };
    plain_lines(text).filter_map(item).filter(room).collect()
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
            Change::Tick { line, words, alike, done } => tick(text, *line, words, alike, *done),
            Change::Add { words } => {
                let added = add(text, words);
                let all = |text: &str| plain_lines(text).filter(|(_, line)| checkbox(line).is_some()).count();
                if all(&added) == all(text) { Err(UNCLOSED) } else { Ok(added) }
            }
            Change::Drop { line, words, alike } => drop_item(text, *line, words, alike),
        }
    }
}

/// What takes back the item added between `was` and `now`, two texts of the note.
pub fn added(was: &str, now: &str) -> Option<Change> {
    // The first line that differs is the item, or the heading made for it.
    let from = was.lines().zip(now.lines()).take_while(|(was, now)| was == now).count();
    let items = || plain_lines(now).filter_map(|(at, line)| Some((at, checkbox(line)?.2)));
    let (line, words) = items().find(|(at, _)| *at >= from)?;
    let alike = items().filter(|(_, of)| *of == words).map(|(at, _)| at).collect();
    Some(Change::Drop { line, words, alike })
}

/// The item `words` read at `line`: where it is now, its mark's place there, and whether it is ticked.
fn find(text: &str, line: usize, words: &str, alike: &[usize]) -> Result<(usize, usize, bool), &'static str> {
    let same = |(at, line)| checkbox(line).filter(|(_, _, of)| of == words).map(|(mark, was, _)| (at, mark, was));
    let found: Vec<(usize, usize, bool)> = plain_lines(text).filter_map(same).collect();
    match found[..] {
        // Moved, but the only one of those words, then as now.
        [one] if alike.len() == 1 => Ok(one),
        // None of those alike moved.
        _ if found.iter().map(|(at, ..)| at).eq(alike) => {
            found.iter().find(|(at, ..)| *at == line).copied().ok_or(MOVED)
        }
        _ => Err(MOVED),
    }
}

fn tick(text: &str, line: usize, words: &str, alike: &[usize], done: bool) -> Result<String, &'static str> {
    let (at, mark, was) = find(text, line, words, alike)?;
    let mut text = text.to_string();
    if was != done {
        let start: usize = text.split_inclusive('\n').take(at).map(str::len).sum();
        text.replace_range(start + mark..start + mark + 1, if done { "x" } else { " " });
    }
    Ok(text)
}

fn drop_item(text: &str, line: usize, words: &str, alike: &[usize]) -> Result<String, &'static str> {
    let (at, _, done) = find(text, line, words, alike)?;
    if done {
        return Err(MOVED);
    }
    Ok(text.split_inclusive('\n').enumerate().filter(|(n, _)| *n != at).map(|(_, line)| line).collect())
}

/// After the last line under the to-do heading; a note with none gets one at its end.
fn add(text: &str, words: &str) -> String {
    let eol = if text.split_inclusive('\n').next().is_some_and(|line| line.ends_with("\r\n")) { "\r\n" } else { "\n" };
    let item = format!("- [ ] {}{eol}", crate::spoken::one_line(words));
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

    /// A read of the note: list mode stays on its item, wherever that is now; one gone, on the list's heading.
    pub(crate) fn todos_read(&mut self, note: Option<String>, listed: Vec<Todo>) {
        use crate::list::ListRow;
        let was = self.list_row();
        let name = match &was {
            Some(ListRow::Todo(line)) => self.projects.todos.name(*line),
            _ => None,
        };
        let todos = &mut self.projects.todos;
        (todos.note, todos.listed) = (note, listed);
        let now = name.as_ref().and_then(|name| todos.line(name)).map(ListRow::Todo);
        self.list_back(match was {
            Some(ListRow::Todo(_)) => Some(ListRow::ProjectGroup(crate::projects::Group::Todo)),
            was => was,
        });
        self.list_back(now);
    }

    /// The box of the item at `line`: ticked in the note, or unticked.
    pub(crate) fn todo_tick(&mut self, line: usize, effects: &mut Vec<crate::Effect>) {
        let Some(note) = self.todo_note(effects) else { return };
        let todos = &mut self.projects.todos;
        let Some(name) = todos.name(line) else { return };
        let alike = todos.listed.iter().filter(|todo| todo.words == name.1).map(|todo| todo.line).collect();
        let Some(todo) = todos.listed.iter_mut().find(|todo| todo.line == line) else { return };
        todo.done = !todo.done;
        let change = Change::Tick { line, words: todo.words.clone(), alike, done: todo.done };
        todos.ticked.insert(name);
        effects.push(crate::Effect::TodoWrite { note, change });
    }

    /// ↵ on a new item: written, and the field waits for the next. An empty one ends it.
    pub(crate) fn todo_submit(&mut self, typed: &str, effects: &mut Vec<crate::Effect>) {
        let words = typed.trim().to_string();
        if words.is_empty() {
            self.inline_input = None;
            return;
        }
        let Some(note) = self.todo_note(effects) else { return };
        self.projects.turned.remove(&crate::projects::Group::Todo);
        self.inline_input =
            Some(crate::inline_input::InlineInput::Todo { text: crate::edit::Field::new("", MAX_WORDS) });
        effects.push(crate::Effect::TodoWrite { note, change: Change::Add { words } });
    }

    /// `words` as the card shows and the note gets them, or why task `task`'s agent may not suggest them now.
    pub fn todo_suggestable(&self, task: crate::tasks::TaskId, words: &str, now: u64) -> Result<String, String> {
        let recent = &self.todo_asks.recent;
        if !self.tasks.open(task) {
            return Err(format!("no open task {task} to ask the user in"));
        }
        if recent.iter().filter(|at| crate::sessions::within_hour(**at, now)).count() >= SUGGESTED_PER_HOUR {
            return Err(format!("{SUGGESTED_PER_HOUR} to-dos suggested in the last hour: wait"));
        }
        let words = crate::spoken::one_line(words);
        let fits = !words.is_empty() && crate::capture::plain(&words, MAX_WORDS) == words;
        if fits {
            Ok(words)
        } else {
            Err(format!("suggest: one line, at most {MAX_WORDS} characters, each one that shows"))
        }
    }

    /// One a task: a newer one takes its place, the same again changes nothing. A refused one counts too.
    pub(crate) fn todo_suggest(&mut self, task: crate::tasks::TaskId, words: &str, why: &str, now: u64) {
        let words = self.todo_suggestable(task, words, now);
        let asks = &mut self.todo_asks;
        asks.recent.retain(|at| crate::sessions::within_hour(*at, now));
        if asks.recent.len() < SUGGESTED_PER_HOUR {
            asks.recent.push(now);
        }
        let Ok(words) = words else { return };
        let why = crate::capture::plain(why, crate::setting_ask::MAX_WHY);
        let same = |ask: &Suggestion| (ask.task, &ask.words, &ask.why) == (task, &words, &why);
        if asks.pending.iter().any(same) {
            return;
        }
        asks.revisions = asks.revisions.saturating_add(1);
        asks.pending.retain(|ask| ask.task != task);
        asks.pending.push(Suggestion { task, words, why, revision: asks.revisions });
    }

    /// The user's click on the card on show. Add leaves it there until the shell has written it, then takes it
    /// away as Dismiss does: one not written can be tried again.
    pub(crate) fn todo_answer(&mut self, revision: u32, add: bool, effects: &mut Vec<crate::Effect>) {
        let ask = self.todo_asks.pending.iter().find(|ask| ask.revision == revision).cloned();
        let Some(ask) = ask.filter(|ask| self.foot_on_show(ask.task)) else { return };
        if add {
            return effects.push(crate::Effect::TodoSuggested { revision, change: Change::Add { words: ask.words } });
        }
        self.todo_asks.pending.retain(|ask| ask.revision != revision);
        self.end_snooze(&crate::talk::Subject::Task(ask.task));
    }

    /// What task `task`'s agent suggests.
    pub fn todo_ask(&self, task: crate::tasks::TaskId) -> Option<&Suggestion> {
        self.todo_asks.pending.iter().find(|ask| ask.task == task)
    }

    /// Its task over, a suggestion has no conversation to be answered in.
    pub(crate) fn settle_todo_asks(&mut self) {
        let tasks = &self.tasks;
        self.todo_asks.pending.retain(|ask| tasks.open(ask.task));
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
        Change::Tick { line, words: words.into(), alike: vec![line], done }
    }

    #[test]
    fn an_agents_to_do_waits_for_the_user_in_its_conversation() {
        use crate::model::{Action, Effect, Model, Origin};
        let mut m = Model::in_workspace();
        m.update(Action::TaskAdd {
            title: "renew it".into(),
            priority: 3,
            state: crate::tasks::State::Triaged,
            tab: None,
            assign: Default::default(),
        });
        let task = m.tasks.list[0].id;
        m.update(Action::SetTodos { note: Some("/n/todo.md".into()), listed: vec![] }.sent_by(Origin::System));
        let suggest = |m: &mut Model, words: &str, now| {
            let action = Action::TodoSuggest { task, words: words.into(), why: "it expires".into(), now };
            assert_eq!(m.update(action.sent_by(Origin::Socket)), [], "{words}");
            m.todo_ask(task).map(|ask| (ask.words.clone(), ask.revision))
        };
        // Not as the card would show it: refused.
        assert_eq!(suggest(&mut m, " \n", 1), None);
        assert_eq!(suggest(&mut m, "a\u{202e}b", 1), None);
        assert_eq!(suggest(&mut m, "made-up  lease", 1), Some(("made-up lease".into(), 1)));
        assert_eq!(suggest(&mut m, "made-up lease", 1), Some(("made-up lease".into(), 1)), "the same again");
        assert_eq!(suggest(&mut m, "made-up domain", 1), Some(("made-up domain".into(), 2)), "a newer one");
        // Its conversation is not on show, then it is; an old card, or a client, adds nothing.
        let add = |revision| Action::TodoAnswer { revision, add: true };
        assert_eq!(m.update(add(2)), []);
        m.update(Action::TaskTalk { id: task });
        assert!(m.asks_user(task));
        assert_eq!((m.update(add(1)), m.update(add(2).sent_by(Origin::Socket))), (vec![], vec![]));
        let change = Change::Add { words: "made-up domain".into() };
        assert!(m.update(add(2)).contains(&Effect::TodoSuggested { revision: 2, change }));
        assert!(m.todo_ask(task).is_some(), "until it is written");
        m.update(Action::TodoAnswer { revision: 2, add: false });
        assert!(m.todo_ask(task).is_none() && !m.asks_user(task));
        // Dismissed: nothing written. Six an hour.
        assert!(suggest(&mut m, "made-up lease", 1).is_some());
        let dismissed = m.update(Action::TodoAnswer { revision: 3, add: false });
        assert!(!dismissed.iter().any(|e| matches!(e, Effect::TodoSuggested { .. })) && m.todo_ask(task).is_none());
        assert_eq!(suggest(&mut m, "one more", 2), None);
        assert!(suggest(&mut m, "an hour later", 2 + crate::sessions::HOUR_MS).is_some());
    }

    #[test]
    fn an_item_added_is_taken_back_the_rest_as_it_was() {
        let add = |text: &str| {
            let now = Change::Add { words: "buy  milk".into() }.apply(text).unwrap();
            let undo = added(text, &now).expect("an item more");
            (now, undo)
        };
        for text in [
            "# To do\n\n- [ ] buy milk\n- [ ] pay\n\n## Backlog\n\n- [ ] buy milk\n",
            "## To do\r\n- [x] buy milk\r\n",
            // One of its words under a later to-do heading stays.
            "# To do\n- [ ] pay\n\n## To-dos\n- [ ] buy milk\n",
        ] {
            let (now, undo) = add(text);
            assert_eq!(undo.apply(&now).as_deref(), Ok(text));
        }
        // Ticked or changed since: refused, never its older twin.
        let (now, undo) = add("# To do\n- [ ] buy milk\n- [ ] pay\n");
        for then in [now.replace("pay\n- [ ]", "pay\n- [x]"), now.replace("pay\n- [ ] buy", "pay\n- [ ] buy oat")] {
            assert_ne!(then, now);
            assert_eq!(undo.apply(&then), Err(MOVED));
        }
        // A note with no heading for it keeps the one made.
        let (now, undo) = add("Notes.\n");
        assert_eq!(undo.apply(&now).as_deref(), Ok("Notes.\n\n## To do\n\n"));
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
        // Done ones take no room; a rule at the top is no front matter.
        assert!(!read(&format!("{}- [ ] b", "- [x] a\n".repeat(MAX_TODOS + 9))).last().unwrap().done);
        assert_eq!(read("---\n- [ ] a\n").len(), 1);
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
        let second = Change::Tick { line: 1, words: "a".into(), alike: vec![0, 1], done: true };
        assert_eq!(second.apply("- [ ] a\n- [ ] a").unwrap(), "- [ ] a\n- [x] a");
        assert!(second.apply("\n- [ ] a\n- [ ] a").is_err(), "the first is on its line now");
        assert!(second.apply("- [ ] a").is_err() && change("a", 1, true).apply("- [ ] a\n- [ ] a").is_err());
    }

    #[test]
    fn an_item_is_added_under_the_to_do_heading() {
        let add = |text: &str| Change::Add { words: " new \n one".into() }.apply(text).unwrap();
        assert_eq!(add(""), "# To do\n\n- [ ] new one\n");
        assert_eq!(add(NOTE), NOTE.replace("- [ ] call\n", "- [ ] call\n- [ ] new one\n"));
        assert_eq!(add("# Week\nwords"), "# Week\nwords\n\n## To do\n\n- [ ] new one\n");
        assert_eq!(add("# TODO\n# Next\n"), "# TODO\n\n- [ ] new one\n# Next\n");
        assert_eq!(add("# To-do\r\n\r\n- [ ] a"), "# To-do\r\n\r\n- [ ] a\r\n- [ ] new one\r\n");
        // Not into a code block left open: it would be no item.
        assert!(Change::Add { words: "a".into() }.apply("# To do\n```\ncode\n").is_err());
        assert_eq!(read(&add("# Week\n- [ ] a\n")).last().map(|t| t.head.clone()), Some(None));
    }

    #[test]
    fn a_dated_note_is_named_by_its_day() {
        let week = "weekly/{year}-w{week}.md";
        let on = |pattern: &str, y, m, d| note_on(pattern, crate::ics::days_from_civil(y, m, d)).unwrap();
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
        m.update(
            Action::SetProjects { unread: false, on: true, listed: vec![], areas: vec![], ideas: None }
                .sent_by(Origin::System),
        );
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
    fn a_read_keeps_the_selection_on_its_item_and_an_old_done_one_stays_away() {
        let mut m = Model::default();
        let set = |text: &str| {
            Action::SetTodos { note: Some("/n/todo.md".into()), listed: read(text) }.sent_by(Origin::System)
        };
        m.update(
            Action::SetProjects { unread: false, on: true, listed: vec![], areas: vec![], ideas: None }
                .sent_by(Origin::System),
        );
        m.update(set("- [x] a\n- [ ] a\n- [ ] b\n"));
        m.update(Action::ToggleSection { section: crate::Section::Projects });
        m.update(Action::TodoTick { line: 1 });
        assert_eq!(m.list_rows()[1..], [ListRow::Todo(1), ListRow::Todo(2)], "the one done before is not shown");
        m.list = Some(2);
        m.update(set("- [ ] new\n- [x] a\n- [x] a\n- [ ] b\n"));
        assert_eq!(m.list_row(), Some(ListRow::Todo(3)));
        m.update(set("- [ ] new\n- [ ] c\n- [ ] d\n- [ ] e\n"));
        assert_eq!(m.list_row(), Some(ListRow::ProjectGroup(Group::Todo)), "gone: never another's row");
    }

    #[test]
    fn items_are_typed_one_after_another() {
        let mut m = model();
        m.update(Action::ProjectGroupFold { group: Group::Todo });
        m.update(Action::ProjectAdd { add: Add::Todo });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("buy milk".into()) });
        let wrote = Effect::TodoWrite { note: "/n/todo.md".into(), change: Change::Add { words: "buy milk".into() } };
        assert_eq!(m.update(Action::InlineSubmit), [wrote]);
        assert!(!m.projects.is_folded(Group::Todo));
        assert_eq!(m.inline_input.as_ref().map(|input| input.text().text()), Some(""));
        m.update(Action::InlineSubmit);
        assert_eq!(m.inline_input, None);
        // No note to write: said, and the words stay.
        m.update(Action::SetTodos { note: None, listed: vec![] }.sent_by(Origin::System));
        m.update(Action::ProjectAdd { add: Add::Todo });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("x".into()) });
        assert!(matches!(m.update(Action::InlineSubmit)[..], [Effect::Notice { .. }]));
        assert!(m.inline_input.is_some());
    }
}
