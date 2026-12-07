//! The conversation drawer's transcript as a web page (`web_conversation` flag): what the page
//! shows, worked out from the transcript (`view`), and what the page may ask back (`ask`), a closed
//! set. Model and tool text is in the view: it goes to the page alone, never to the socket's state.
//! Design: `docs/ai/web-conversation.md`.

use serde::Serialize;
use serde_json::Value;

use crate::gist::{self, Gist, Kind};
use crate::transcript::{self, Call, Entry, Item, NoteKind, Notice, Status, Transcript, clean};

/// What the page shows of one conversation, top to bottom.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct View {
    /// The transcript's revision it was made at (`Transcript::revision`): the page's messages
    /// carry it back, and a click on a row changed since is refused (`ask`).
    pub revision: u64,
    /// Entries dropped from memory: the session's file has them.
    pub dropped: usize,
    pub rows: Vec<Row>,
    /// The thinking line at the stream's end, while a turn runs.
    pub working: Option<Working>,
    /// Reduce Motion, or nothing to sweep for (`Model::working_sweeps`): every glyph still.
    pub still: bool,
}

/// One row of the stream. `id`: its entry's number (a group's: its first entry's); `born`, on a
/// row the user may click, the revision its entry was added at (`Item::born`): a click on a
/// replaced one is refused.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Row {
    /// The user's message.
    You {
        id: u64,
        text: String,
    },
    /// The agent's prose, markdown: the shell parses it as the native drawer does.
    Say {
        id: u64,
        born: u64,
        text: String,
        streaming: bool,
    },
    /// A run of calls (`transcript::groups`): its title (none: its count says it), its calls'
    /// states as the meter counts them, its rows while open.
    Group {
        id: u64,
        born: u64,
        title: Option<String>,
        count: usize,
        done: usize,
        failed: usize,
        running: bool,
        open: bool,
        /// How long it took (`Group::took`, `48s`); none while a call runs and the glyphs are still.
        time: Option<String>,
        calls: Vec<CallRow>,
    },
    Call(CallRow),
    /// A muted line of the CLI's: fixed words, then its own.
    Note {
        id: u64,
        lead: String,
        text: String,
    },
    /// Words of ottospace's own; the shell says them (`notice_text`).
    Notice {
        id: u64,
        notice: Notice,
    },
    /// A call denied without asking.
    Denied {
        id: u64,
        line: String,
    },
}

/// The icon a call's row shows, by what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Icon {
    Shell,
    Read,
    Edit,
    Search,
    Web,
    Agent,
    Skill,
    Tool,
}

/// A call's row. `words`: what it did (a command's description, else its gist's line); `code`:
/// the command under them; `mono`: `words` is a command itself. Open: what it was given (`input`)
/// and printed (`output`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CallRow {
    pub id: u64,
    pub born: u64,
    pub state: Call,
    pub icon: Icon,
    /// Its tool's name, for its tooltip.
    pub tool: String,
    pub words: String,
    pub code: Option<String>,
    pub mono: bool,
    /// A background shell: one row that changes in place.
    pub background: bool,
    /// A sub-agent's call, under the one that started it.
    pub sub: bool,
    pub added: usize,
    pub removed: usize,
    pub open: bool,
    /// How long it took, or running its clock (`transcript::call_time`); none while it runs and the
    /// glyphs are still: a frozen clock would lie.
    pub time: Option<String>,
    pub input: Option<String>,
    pub output: Option<String>,
}

/// The thinking line: what it says (`working::line`), how long the turn has run (the page counts
/// on from there) and its output tokens once counted (`↓ 2.1k tokens`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Working {
    pub label: String,
    pub elapsed_ms: u64,
    pub tokens: Option<String>,
}

/// What `view` reads besides the transcript: the shell's look (rows and groups the user opened),
/// the sub-agent drilled into, the task's repository, the time and whether glyphs stay still.
pub struct Look<'a> {
    pub group_open: &'a dyn Fn(u64) -> bool,
    pub row_open: &'a dyn Fn(u64) -> bool,
    pub drilled: Option<&'a str>,
    pub repo: Option<&'a str>,
    pub now: u64,
    pub calm: bool,
    pub still: bool,
}

/// The page's view of `t`: the native drawer's rows, decided the same way (`transcript::groups`:
/// a run of calls is one group, open only by the user's hand).
pub fn view(t: &Transcript, look: &Look) -> View {
    let mine = |item: &&Item| match (look.drilled, &item.entry) {
        (None, _) => true,
        (Some(id), Entry::Tool { parent: Some(of), .. }) => of == id,
        _ => false,
    };
    let all: Vec<&Item> = t.items().filter(mine).collect();
    let groups = transcript::groups(&all, look.group_open);
    let mut rows = Vec::new();
    let mut n = 0;
    while n < all.len() {
        if let Some(group) = groups.iter().find(|group| group.items.start == n) {
            let count = |state| group.calls.iter().filter(|call| **call == state).count();
            // As the native head: no time while a call runs and the glyphs are still.
            let ticks = count(Call::Running) == 0 || !look.still;
            let time = group.took(&all, look.now).filter(|_| ticks).map(transcript::lasted);
            let calls = match group.open {
                true => all[group.items.clone()].iter().filter_map(|item| call_row(item, look)).collect(),
                false => Vec::new(),
            };
            rows.push(Row::Group {
                id: all[n].id,
                born: all[n].born,
                title: group.title.clone(),
                count: group.calls.len(),
                done: count(Call::Done),
                failed: count(Call::Failed),
                running: count(Call::Running) > 0,
                open: group.open,
                time,
                calls,
            });
            n = group.items.end;
            continue;
        }
        rows.extend(row(all[n], look));
        n += 1;
    }
    let working = t.turn.as_ref().map(|turn| Working {
        label: crate::working::line(turn.tool.as_deref(), turn.since, look.now, look.calm),
        elapsed_ms: look.now.saturating_sub(turn.since),
        tokens: turn.tokens.map(|n| format!("↓ {} tokens", crate::working::tokens(n))),
    });
    View { revision: t.revision(), dropped: t.dropped, rows, working, still: look.still }
}

fn row(item: &Item, look: &Look) -> Option<Row> {
    let id = item.id;
    Some(match &item.entry {
        Entry::User { text } => Row::You { id, text: clean(text.text()) },
        Entry::Assistant { text, streaming } => {
            Row::Say { id, born: item.born, text: text.text().to_string(), streaming: *streaming }
        }
        Entry::Tool { .. } => Row::Call(call_row(item, look)?),
        Entry::Note { note, text } => {
            let text = note_words(text.text());
            Row::Note { id, lead: note_lead(*note, text.is_empty()), text }
        }
        Entry::AutoDenied { tool, label, reason, .. } => {
            Row::Denied { id, line: clean(&denied_line(reason, tool, label)) }
        }
        Entry::Notice(notice) => Row::Notice { id, notice: notice.clone() },
    })
}

/// A note's own words: untrusted, cleaned, on one line, after its fixed ones (`note_lead`).
pub fn note_words(text: &str) -> String {
    clean(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A call's line with no gist to say it: `Bash · ls`.
pub fn tool_line(tool: &str, label: &str) -> String {
    format!("{tool} · {label}")
}

/// A call denied without asking: `Denied without asking (rule): Bash · rm`.
pub fn denied_line(reason: &str, tool: &str, label: &str) -> String {
    format!("Denied without asking ({reason}): {}", tool_line(tool, label))
}

/// The fixed words before a note's own, e.g. "Subtask done:".
pub fn note_lead(note: NoteKind, empty: bool) -> String {
    match note {
        NoteKind::Subtask => "Started a subtask:".into(),
        NoteKind::Ended { status: Status::Completed } => "Subtask done:".into(),
        NoteKind::Ended { status: Status::Failed } => "Subtask failed:".into(),
        NoteKind::Ended { status: Status::Stopped } => "Subtask stopped:".into(),
        NoteKind::Ended { status: Status::Other } => "Subtask ended:".into(),
        NoteKind::Notification => "Claude Code:".into(),
        NoteKind::Answered { answered, of } if empty => format!("You answered {answered} of {of}."),
        NoteKind::Answered { answered, of } => format!("You answered {answered} of {of} ·"),
    }
}

/// A call's icon: by its gist's kind, a skill's by its tool (as `gist::claude` reads tools by name).
fn icon(tool: &str, gist: Option<&Gist>, edits: bool) -> Icon {
    if tool == "Skill" {
        return Icon::Skill;
    }
    match gist.map(|gist| gist.kind) {
        Some(Kind::Command) => Icon::Shell,
        Some(Kind::Path) if edits => Icon::Edit,
        Some(Kind::Path) => Icon::Read,
        Some(Kind::Pattern) => Icon::Search,
        Some(Kind::Host | Kind::Query) => Icon::Web,
        Some(Kind::Subtask) => Icon::Agent,
        Some(Kind::Argument) | None => Icon::Tool,
    }
}

fn call_row(item: &Item, look: &Look) -> Option<CallRow> {
    let Entry::Tool { parent, tool, label, detail, state, task, diff, gist, output, .. } = &item.entry else {
        return None;
    };
    let open = (look.row_open)(item.id);
    let shape = diff.as_ref().map(|diff| diff.shape());
    let (words, code, mono) = match gist {
        Some(gist) => {
            let line = gist.line(look.repo);
            match (gist.kind, gist.note()) {
                (Kind::Command, Some(note)) => (note, Some(line), false),
                (Kind::Command, None) => (line, None, true),
                _ => (line, None, false),
            }
        }
        None => (clean(&tool_line(tool, label)), None, false),
    };
    // Open: a command whole and what it printed (cleaned, credential-shaped parts hidden), else its detail.
    let command = gist.as_ref().and_then(Gist::command);
    let input = open.then(|| command.clone().unwrap_or_else(|| clean(detail.text())));
    let output = output.as_ref().filter(|_| open && command.is_some()).map(|output| {
        let printed = transcript::details(output.text());
        transcript::cut(&printed, gist::MAX_OUTPUT).to_string()
    });
    Some(CallRow {
        id: item.id,
        born: item.born,
        state: state.with(*task),
        icon: icon(tool, gist.as_ref(), diff.is_some()),
        tool: clean(tool),
        words,
        code,
        mono,
        background: task.is_some() && gist.as_ref().is_some_and(|gist| gist.kind == Kind::Command),
        sub: parent.is_some(),
        added: shape.as_ref().map_or(0, |shape| shape.added),
        removed: shape.as_ref().map_or(0, |shape| shape.removed),
        open,
        time: item.entry.took(look.now).filter(|(_, running)| !running || !look.still).map(transcript::call_time),
        input,
        output,
    })
}

/// The most bytes of one message from the page.
pub const MAX_ASK: usize = 256 << 10;
/// The most control rects one message reports.
pub const MAX_RECTS: usize = 2000;

/// What the page may ask, a closed set. Each comes from the user's hand on the page (only the
/// user's pointer reaches it), so the shell carries it out as the user's.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// The page loaded: it wants the whole view.
    Ready,
    /// The rest carry the revision the page drew (`View::revision`) and are refused when what they
    /// name is another entry since (a replaced file's rows).
    /// Open or close the group whose first row is `id`, as its head's click.
    Group(u64),
    /// Open or close call row `id`, as its click.
    Row(u64),
    /// Link `n` of reply `id` as drawn at revision `rev`, in the order its markdown listed them
    /// then (`⌘`: as the native ⌘-click). A reply that grows keeps its links: the shell reads
    /// them from that revision's push.
    Link { id: u64, n: usize, rev: u64, cmd: bool },
    /// Where the page drew its controls, in points from its top-left: sneak labels and tests'
    /// clicks find them. Each id is one the native drawer gives the same control.
    Controls(Vec<(String, [f32; 4])>),
}

/// `message` from the page, read against what it shows (`view`) and its conversation's key
/// (`talk::key`). Refused: anything but the closed set, or about a row not on show.
pub fn ask(message: &str, view: &View, key: &str) -> Result<Ask, String> {
    if message.len() > MAX_ASK {
        return Err("too long".into());
    }
    let value: Value = serde_json::from_str(message).map_err(|_| "not JSON".to_string())?;
    // A click on another conversation's page, heard after the switch: its ids are not this one's.
    if value["t"] != "ready" && value["key"].as_str() != Some(key) {
        return Err("another conversation's".into());
    }
    let id = || value["id"].as_u64().ok_or_else(|| "no id".to_string());
    // Each clickable row by id, with its revision.
    let groups = || {
        view.rows.iter().filter_map(|row| match row {
            Row::Group { id, born, .. } => Some((*id, *born)),
            _ => None,
        })
    };
    let calls = || {
        view.rows.iter().flat_map(|row| match row {
            Row::Call(call) => vec![(call.id, call.born)],
            Row::Group { calls, .. } => calls.iter().map(|call| (call.id, call.born)).collect(),
            _ => Vec::new(),
        })
    };
    let says = || {
        view.rows.iter().filter_map(|row| match row {
            Row::Say { id, born, .. } => Some((*id, *born)),
            _ => None,
        })
    };
    // The row `id` among `rows` (each with when it was added), the entry the page drew: not one
    // added since under its id (a watched file read anew). One that only changed is the same.
    let drawn = |rows: Vec<(u64, u64)>, id: u64| -> Result<(), String> {
        let seen = value["rev"].as_u64().ok_or("no revision")?;
        let (_, rev) = rows.into_iter().find(|(of, _)| *of == id).ok_or("not on show")?;
        if rev > seen { Err("another entry since it was drawn".into()) } else { Ok(()) }
    };
    match value["t"].as_str() {
        Some("ready") => Ok(Ask::Ready),
        Some("group") => {
            let id = id()?;
            drawn(groups().collect(), id).map(|()| Ask::Group(id))
        }
        Some("row") => {
            let id = id()?;
            drawn(calls().collect(), id).map(|()| Ask::Row(id))
        }
        Some("link") => {
            let id = id()?;
            let n = value["n"].as_u64().ok_or("no link")? as usize;
            let rev = value["rev"].as_u64().unwrap_or_default();
            drawn(says().collect(), id).map(|()| Ask::Link { id, n, rev, cmd: value["cmd"] == true })
        }
        Some("controls") => {
            let rects = value["rects"].as_array().ok_or("no rects")?;
            if rects.len() > MAX_RECTS {
                return Err("too many rects".into());
            }
            let known = |name: &str| {
                let (kind, rest) = name.split_once(':')?;
                let n: u64 = rest.strip_prefix(key)?.strip_prefix(':')?.parse().ok()?;
                match kind {
                    "chat-group" => groups().any(|(g, _)| g == n).then_some(()),
                    "chat-row" => calls().any(|(c, _)| c == n).then_some(()),
                    _ => None,
                }
            };
            let mut out = Vec::new();
            for rect in rects {
                let name = rect[0].as_str().ok_or("no control id")?;
                let at: Vec<f32> = (1..5).filter_map(|i| rect[i].as_f64()).map(|v| v as f32).collect();
                if at.len() != 4 || at.iter().any(|v| !v.is_finite()) || at[2] < 0. || at[3] < 0. {
                    return Err("not a rect".into());
                }
                known(name).ok_or_else(|| format!("not a control on show: {name}"))?;
                out.push((name.to_string(), [at[0], at[1], at[2], at[3]]));
            }
            Ok(Ask::Controls(out))
        }
        _ => Err("not a message the page may send".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::{Event, Text, Turn};
    use serde_json::json;

    fn start(id: &str, tool: &str, input: Value, parent: Option<&str>) -> Event {
        Event::ToolStart {
            id: id.into(),
            parent: parent.map(str::to_string),
            tool: tool.into(),
            station: crate::activity::Station::Shell,
            label: tool.into(),
            detail: Text::new(&input.to_string()),
            diff: crate::diff::claude(tool, &input),
            gist: gist::claude(tool, &input),
        }
    }

    fn end(id: &str, failed: bool) -> Event {
        Event::ToolEnd { id: id.into(), failed, output: Some(Text::new("printed")) }
    }

    /// Prose, two calls (a run: one group), prose, one call alone.
    fn transcript() -> Transcript {
        let mut t = Transcript::default();
        let events = [
            Event::Text { text: Text::new("Looking.") },
            start("a", "Bash", json!({"command": "ls", "description": "List it"}), None),
            end("a", false),
            start("b", "Edit", json!({"file_path": "/r/src/a.rs", "old_string": "x", "new_string": "y\nz"}), None),
            end("b", true),
            Event::Text { text: Text::new("Done.") },
            start("c", "Grep", json!({"pattern": "fn", "path": "/r/src"}), None),
        ];
        for event in events {
            t.fold(event, 1);
        }
        t
    }

    fn look<'a>(group: &'a dyn Fn(u64) -> bool, row: &'a dyn Fn(u64) -> bool) -> Look<'a> {
        Look {
            group_open: group,
            row_open: row,
            drilled: None,
            repo: Some("/r"),
            now: 61_000,
            calm: false,
            still: false,
        }
    }

    fn kinds(view: &View) -> Vec<&'static str> {
        view.rows
            .iter()
            .map(|row| match row {
                Row::You { .. } => "you",
                Row::Say { .. } => "say",
                Row::Group { .. } => "group",
                Row::Call(_) => "call",
                Row::Note { .. } => "note",
                Row::Notice { .. } => "notice",
                Row::Denied { .. } => "denied",
            })
            .collect()
    }

    #[test]
    fn a_run_of_calls_is_one_closed_group_and_a_lone_call_a_row() {
        let t = transcript();
        let view = view(&t, &look(&|_| false, &|_| false));
        assert_eq!(kinds(&view), ["say", "group", "say", "call"]);
        let Row::Group { title, count, done, failed, running, open, calls, .. } = &view.rows[1] else { panic!() };
        assert_eq!(
            (title.as_deref(), *count, *done, *failed, *running, *open),
            (Some("Looking"), 2, 1, 1, false, false)
        );
        assert!(calls.is_empty(), "a closed group sends no rows");
        let Row::Call(lone) = &view.rows[3] else { panic!() };
        assert_eq!((lone.icon, lone.state, lone.words.as_str()), (Icon::Search, Call::Running, "fn in src"));
    }

    #[test]
    fn calls_and_groups_say_how_long_they_took_and_a_still_clock_says_nothing() {
        let mut t = Transcript::default();
        t.fold(start("a", "Bash", json!({"command": "ls"}), None), 1_000);
        t.fold(end("a", false), 3_000);
        t.fold(start("b", "Bash", json!({"command": "pwd"}), None), 4_000);
        let first = t.items().next().map(|item| item.id).unwrap();
        let opened = |id| id == first;
        let times = |t: &Transcript, still| {
            let look = Look { still, ..look(&opened, &|_| false) };
            let Row::Group { time, calls, .. } = &view(t, &look).rows[0] else { panic!() };
            (time.clone(), calls.iter().map(|call| call.time.clone()).collect::<Vec<_>>())
        };
        // Running: its clock, the group's time to now (61s).
        assert_eq!(times(&t, false), (Some("1m 00s".into()), vec![Some("2s".into()), Some("0:57".into())]));
        // Still: the ended call keeps its time, the running one and the group show none.
        assert_eq!(times(&t, true), (None, vec![Some("2s".into()), None]));
        t.fold(end("b", false), 9_000);
        assert_eq!(times(&t, true), (Some("8s".into()), vec![Some("2s".into()), Some("5s".into())]));
    }

    #[test]
    fn an_opened_group_has_its_rows_each_with_its_icon_words_and_counts() {
        let t = transcript();
        let first = t.items().nth(1).map(|item| item.id).unwrap();
        let view = view(&t, &look(&|id| id == first, &|_| false));
        let Row::Group { open: true, calls, .. } = &view.rows[1] else { panic!("{:?}", view.rows[1]) };
        let shell = &calls[0];
        assert_eq!((shell.icon, shell.words.as_str(), shell.code.as_deref()), (Icon::Shell, "List it", Some("ls")));
        let edit = &calls[1];
        assert_eq!((edit.icon, edit.state, edit.added, edit.removed), (Icon::Edit, Call::Failed, 2, 1));
        assert_eq!(edit.words, "src/a.rs");
        assert!(calls.iter().all(|call| !call.open && call.input.is_none()), "closed rows carry no body");
    }

    #[test]
    fn an_opened_command_row_carries_the_command_and_what_it_printed() {
        let t = transcript();
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let (first, shell) = (ids[1], ids[1]);
        let view = view(&t, &look(&|id| id == first, &|id| id == shell));
        let Row::Group { calls, .. } = &view.rows[1] else { panic!() };
        assert_eq!((calls[0].input.as_deref(), calls[0].output.as_deref()), (Some("ls"), Some("printed")));
    }

    #[test]
    fn the_working_line_is_the_turns_label_and_how_long_it_ran() {
        let mut t = transcript();
        t.turn = Some(Turn { since: 1_000, tool: None, tokens: None });
        let view = view(&t, &look(&|_| false, &|_| false));
        let working = view.working.expect("a turn runs");
        assert_eq!((working.elapsed_ms, working.tokens), (60_000, None));
        assert!(crate::working::VERBS.contains(&working.label.as_str()));
        t.turn = Some(Turn { since: 1_000, tool: Some("cargo test".into()), tokens: Some(2_150) });
        let view = super::view(&t, &look(&|_| false, &|_| false));
        let working = view.working.map(|w| (w.label, w.tokens));
        assert_eq!(working, Some(("Working · cargo test".into(), Some("↓ 2.1k tokens".into()))));
    }

    #[test]
    fn a_sub_agents_view_is_its_own_calls_alone() {
        let mut t = Transcript::default();
        t.fold(start("a", "Agent", json!({"description": "Find it", "prompt": "p"}), None), 1);
        t.fold(start("s", "Read", json!({"file_path": "/r/x"}), Some("a")), 1);
        let mut l = look(&|_| false, &|_| false);
        l.drilled = Some("a");
        let view = view(&t, &l);
        let Row::Call(call) = &view.rows[0] else { panic!() };
        assert_eq!((view.rows.len(), call.sub, call.icon), (1, true, Icon::Read));
    }

    #[test]
    fn the_page_asks_only_the_closed_set_about_rows_on_show() {
        let t = transcript();
        let view = view(&t, &look(&|_| false, &|_| false));
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let (say, group, lone) = (ids[0], ids[1], ids[4]);
        let asked = |mut m: Value| {
            m.as_object_mut().map(|m| m.extend([("key".into(), json!("1")), ("rev".into(), json!(view.revision))]));
            ask(&m.to_string(), &view, "1")
        };
        assert_eq!(asked(json!({"t": "ready"})), Ok(Ask::Ready));
        assert_eq!(asked(json!({"t": "group", "id": group})), Ok(Ask::Group(group)));
        assert_eq!(asked(json!({"t": "row", "id": lone})), Ok(Ask::Row(lone)));
        assert_eq!(
            asked(json!({"t": "link", "id": say, "n": 0, "cmd": true})),
            Ok(Ask::Link { id: say, n: 0, rev: view.revision, cmd: true })
        );
        // A row inside a closed group is not on show; a group's id is not a row's; a call has no links.
        assert!(asked(json!({"t": "row", "id": ids[2]})).is_err());
        assert!(asked(json!({"t": "group", "id": lone})).is_err());
        assert!(asked(json!({"t": "link", "id": lone, "n": 0})).is_err());
        // Another conversation's click, or one that names none, is not this one's.
        for stale in [json!({"t": "group", "id": group, "key": "2"}), json!({"t": "group", "id": group})] {
            assert!(ask(&stale.to_string(), &view, "1").is_err(), "{stale}");
        }
        // Nothing outside the set: no action by name, no URL, no key.
        for refused in [
            json!({"t": "action", "action": "Quit"}),
            json!({"t": "open", "url": "https://example.com"}),
            json!({"t": "group"}),
            json!({"id": group}),
            json!("ready"),
        ] {
            assert!(asked(refused.clone()).is_err(), "{refused}");
        }
        assert!(ask("{", &view, "1").is_err());
        assert!(ask(&" ".repeat(MAX_ASK + 1), &view, "1").is_err());
    }

    #[test]
    fn a_change_to_an_entry_bumps_its_revision_and_a_new_read_keeps_counting() {
        let mut t = Transcript::default();
        t.fold(Event::TextDelta { text: Text::new("Hel") }, 1);
        let rev = |t: &Transcript| t.items().last().map(|item| item.rev);
        let first = rev(&t);
        t.fold(Event::TextDelta { text: Text::new("lo") }, 1);
        assert!(rev(&t) > first, "a reply that grows is changed");
        // Full (`MAX_TEXT`): a delta keeps nothing and changes nothing.
        t.fold(Event::TextDelta { text: Text::new(&"x".repeat(transcript::MAX_TEXT)) }, 1);
        let full = (rev(&t), t.revision());
        t.fold(Event::TextDelta { text: Text::new("more") }, 1);
        assert_eq!((rev(&t), t.revision()), full);
        let (grown, total) = (rev(&t), t.revision());
        t.fold(start("a", "Bash", json!({"command": "ls"}), None), 1);
        assert_eq!(t.items().next().map(|item| item.rev), Some(grown.unwrap_or(0) + 1), "settled: changed");
        assert!(t.revision() > total);
        // A watched file read anew: its ids start again, its revisions do not.
        let before = t.revision();
        t.fold(Event::WatchFromStart, 1);
        t.fold(Event::Text { text: Text::new("other") }, 1);
        assert!(t.items().next().is_some_and(|item| item.id == 0 && item.rev > before));
    }

    #[test]
    fn a_click_on_an_entry_replaced_since_the_page_drew_it_is_refused() {
        let mut t = transcript();
        let drawn = view(&t, &look(&|_| false, &|_| false));
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let (say, group, lone) = (ids[0], ids[1], ids[4]);
        let click = |m: Value, at: u64, view: &View| {
            let mut m = m;
            m.as_object_mut().map(|m| m.extend([("key".into(), json!("1")), ("rev".into(), json!(at))]));
            ask(&m.to_string(), view, "1")
        };
        // The lone call ends after the page drew it: the same entry, its click still its own.
        t.fold(end("c", false), 2);
        let now = view(&t, &look(&|_| false, &|_| false));
        assert_eq!(click(json!({"t": "row", "id": lone}), drawn.revision, &now), Ok(Ask::Row(lone)));
        assert_eq!(click(json!({"t": "group", "id": group}), drawn.revision, &now), Ok(Ask::Group(group)));
        // No revision: none.
        assert!(ask(&json!({"t": "group", "id": group, "key": "1"}).to_string(), &now, "1").is_err());
        // A watched file read anew: its ids start again, each another entry than the one drawn.
        t.fold(Event::WatchFromStart, 3);
        t.fold(Event::Text { text: Text::new("Looking.") }, 3);
        t.fold(start("a", "Bash", json!({"command": "ls"}), None), 3);
        t.fold(start("b", "Bash", json!({"command": "pwd"}), None), 3);
        let replaced = view(&t, &look(&|_| false, &|_| false));
        assert!(click(json!({"t": "link", "id": say, "n": 0}), drawn.revision, &replaced).is_err());
        assert!(click(json!({"t": "group", "id": group}), drawn.revision, &replaced).is_err());
        let link = click(json!({"t": "link", "id": say, "n": 0}), replaced.revision, &replaced);
        assert_eq!(link, Ok(Ask::Link { id: say, n: 0, rev: replaced.revision, cmd: false }));
    }

    #[test]
    fn the_pages_controls_are_the_native_ids_of_rows_on_show() {
        let t = transcript();
        let view = view(&t, &look(&|_| false, &|_| false));
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let rect = |name: String| json!([name, 1.0, 2.0, 30.0, 4.0]);
        let m = json!({"t": "controls", "key": "1", "rects": [rect(format!("chat-group:1:{}", ids[1])), rect(format!("chat-row:1:{}", ids[4]))]});
        let Ok(Ask::Controls(rects)) = ask(&m.to_string(), &view, "1") else { panic!() };
        assert_eq!(rects[0], (format!("chat-group:1:{}", ids[1]), [1., 2., 30., 4.]));
        for wrong in [
            json!({"t": "controls", "key": "1", "rects": [rect("talk:talk-start".into())]}),
            json!({"t": "controls", "key": "1", "rects": [rect(format!("chat-group:2:{}", ids[1]))]}),
            json!({"t": "controls", "key": "1", "rects": [rect(format!("chat-row:1:{}", ids[2]))]}),
            json!({"t": "controls", "key": "1", "rects": [[format!("chat-row:1:{}", ids[4]), 0, 0, -1, 1]]}),
            json!({"t": "controls", "key": "1", "rects": [[format!("chat-row:1:{}", ids[4]), 0, 0]]}),
        ] {
            assert!(ask(&wrong.to_string(), &view, "1").is_err(), "{wrong}");
        }
        let many =
            json!({"t": "controls", "key": "1", "rects": vec![rect(format!("chat-row:1:{}", ids[4])); MAX_RECTS + 1]});
        assert!(ask(&many.to_string(), &view, "1").is_err());
    }
}
