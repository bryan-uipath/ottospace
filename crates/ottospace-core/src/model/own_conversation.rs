//! What `config.ts` reads of a task's conversation (`tasks.conversation`): each entry of its transcript a row, in `api.ts`'s
//! words. The shell hides the live passes in it, as in a list (`own_lists`).

use std::collections::HashMap;

use serde_json::{Value, json};

use super::Model;
use crate::chat_page::{captured, denied_line, note_lead, note_words, unknown_line};
use crate::talk::Subject;
use crate::tasks::TaskId;
use crate::transcript::{Entry, Item, MAX_TEXT, NoteKind, Notice, Transcript, View, clean, drawn, notice_text};

/// A task's conversation as it is now, its rows not made yet.
pub(super) struct Said<'a> {
    pub run: u64,
    pub mode: &'static str,
    /// It had older rows, no longer kept.
    pub cut: bool,
    pub transcript: Option<&'a Transcript>,
    pub captured: Option<(u64, usize)>,
}

/// What a row is made of but its item: it is as it was while this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    /// No other entry's, of any transcript (`Transcript::numbered`).
    rev: u64,
    parent: Option<u64>,
    pictures: usize,
}

impl<'a> Said<'a> {
    /// Its rows in the order shown, each with its stamp.
    pub(super) fn rows(&self) -> Vec<(&'a Item, Stamp)> {
        let items: Vec<&Item> = self.transcript.into_iter().flat_map(|t| t.items()).collect();
        // A sub-agent's call names its parent's by the runner's id: here, by its row's.
        let calls: HashMap<&str, u64> = items
            .iter()
            .filter_map(|item| match &item.entry {
                Entry::Tool { id, .. } => Some((id.as_str(), item.id)),
                _ => None,
            })
            .collect();
        let stamp = |item: &Item| Stamp {
            rev: item.rev,
            parent: match &item.entry {
                Entry::Tool { parent: Some(of), .. } => calls.get(of.as_str()).copied(),
                _ => None,
            },
            pictures: item.entry.images().len() + self.captured.filter(|(at, _)| *at == item.id).map_or(0, |(_, n)| n),
        };
        drawn(items).into_iter().map(|item| (item, stamp(item))).collect()
    }
}

impl Model {
    /// Task `task`'s, as it is now; none: no such task.
    pub(super) fn own_said(&self, task: TaskId) -> Option<Said<'_>> {
        self.tasks.get(task)?;
        let subject = Subject::Task(task);
        let chat = self.chat(&subject);
        let session = self.session_of(&subject);
        // Where its agent runs now, though the setting changed since; else where it would.
        let here = chat.is_some_and(|chat| chat.transcript.live) || self.on_worker(&subject);
        let there = !here && (self.agents.contains(&subject) || self.session_away(task));
        let chats = here || (!there && self.talk_view(&subject) == View::Native);
        // Its chat's record: a first message shown before its task starts is not sent, and while it runs in a terminal an
        // earlier chat's is not its.
        let own = chat.map(|chat| &chat.transcript).filter(|t| !t.preview && (!there || t.watched));
        // Its session's file, if anything on show has it read: newer than the record of one in a terminal, not being watched.
        let file = session.as_ref().and_then(|session| self.follows.get(session));
        let first = own.filter(|t| here || self.watching(&subject) || (chats && t.items().next().is_some()));
        let transcript = first.or(file).or(own);
        Some(Said {
            run: chat.map_or(0, |chat| chat.run),
            mode: if chats { "chat" } else { "terminal" },
            cut: transcript.is_some_and(|t| t.dropped > 0),
            transcript,
            captured: transcript.and_then(|t| captured(self, &subject, t)).map(|(at, all)| (at, all.len())),
        })
    }

    /// Task `task`'s rows; none: no such task. Never what the user typed and did not send.
    pub(super) fn own_conversation(&self, task: TaskId) -> Option<Value> {
        let said = self.own_said(task)?;
        let rows: Value = said.rows().iter().map(|(item, stamp)| row(item, stamp)).collect();
        Some(json!({ "task": task, "run": said.run, "mode": said.mode, "rows": rows, "cut": said.cut }))
    }
}

pub(super) fn row(item: &Item, stamp: &Stamp) -> Value {
    let id = item.id;
    let part = item.part
        || match &item.entry {
            Entry::Assistant { streaming: true, .. } => true,
            // Cut there, at a character: a note's words by its runner's reader, but your answers.
            Entry::Note { note, text } if !matches!(note, NoteKind::Answered { .. }) => {
                text.len() + 3 >= crate::glance::MAX_DETAIL
            }
            Entry::User { text, .. } | Entry::Assistant { text, .. } | Entry::Peer { text, .. } => {
                text.len() + 3 >= MAX_TEXT
            }
            _ => false,
        };
    let words = |text: &str| {
        let said = clean(text);
        if part { whole(&said).to_string() } else { said }
    };
    let notice = |text: &str| json!({ "id": id, "kind": "notice", "text": words(text) });
    let peer = |from: &str, text: &str| json!({ "id": id, "kind": "peer", "from": clean(from), "text": words(text) });
    match &item.entry {
        Entry::User { text, .. } => match crate::drafts::received(text.text()) {
            // Another task's agent wrote it: never as the user's words.
            Some(from) => peer(&from.name, &from.text),
            None => json!({ "id": id, "kind": "user", "text": words(text.text()), "images": stamp.pictures }),
        },
        // Taloplex's own words to it.
        Entry::Peer { text, ours: true, .. } => notice(text.text()),
        Entry::Peer { name, text, .. } => peer(name.text(), text.text()),
        Entry::Assistant { text, streaming } => {
            json!({ "id": id, "kind": "assistant", "text": words(text.text()), "streaming": streaming })
        }
        Entry::Tool { tool, label, state, task, .. } => {
            // An MCP tool is `server/tool` to every reader, or `mcp` if a name is not plain (`station::tool_label`).
            let mcp = tool.split_once('/').map(|(server, _)| server).or((tool == "mcp").then_some("mcp"));
            json!({
                "id": id, "kind": "call", "tool": clean(tool), "label": clean(label), "mcp": mcp,
                "state": state.with(*task), "parent": stamp.parent,
            })
        }
        Entry::Note { note: NoteKind::Unknown { times }, text } => notice(&unknown_line(text.text(), *times)),
        Entry::Note { note, text } => {
            let words = note_words(text.text());
            notice(format!("{} {words}", note_lead(*note, words.is_empty())).trim_end())
        }
        Entry::AutoDenied { tool, label, reason, .. } => notice(&denied_line(reason, tool, label)),
        Entry::Notice(said @ Notice::Denied { message: Some(message), .. }) => {
            notice(&format!("{} You said: {message}", notice_text(said)))
        }
        Entry::Notice(said) => notice(&notice_text(said)),
    }
}

/// `text`, a part of one, without the run of hex digits it ends in, or starts with, if that may be a part of a live pass or
/// token: only a whole one is hidden. Up to 12 digits give none away.
fn whole(text: &str) -> &str {
    let hex = |c: char| c.is_ascii_hexdigit();
    let text = Some(text.trim_end_matches(hex)).filter(|short| text.len() - short.len() > 12).unwrap_or(text);
    Some(text.trim_start_matches(hex)).filter(|short| text.len() - short.len() > 12).unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::applets::Refused;
    use crate::model::config_ts::Ask;
    use crate::model::remote::tests::asking;
    use crate::model::{Action, Origin};
    use crate::status_bar::Usage;
    use crate::transcript::{Event, Text};

    fn read(m: &Model, task: TaskId) -> Value {
        m.own_list(&Ask::Conversation(task), 20, &Usage::default()).unwrap()
    }

    fn item(entry: Entry) -> Item {
        Item { id: 1, rev: 1, born: 1, there: None, part: false, entry }
    }

    fn call(id: &str, parent: Option<&str>, tool: &str) -> Event {
        Event::ToolStart {
            id: id.into(),
            parent: parent.map(String::from),
            tool: tool.into(),
            station: crate::activity::Station::Mcp,
            label: "made up".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        }
    }

    #[test]
    fn a_conversations_rows_are_what_was_said_and_called_in_order_and_never_a_draft() {
        let mut m = asking();
        let chat = m.chat_mut(&Subject::Task(1)).unwrap();
        chat.run = 3;
        chat.draft = crate::edit::Field::of_lines("not sent");
        let t = &mut chat.transcript;
        t.fold(call("a", None, "Agent"), 2);
        t.fold(call("b", Some("a"), "github/create_issue"), 3);
        t.fold(call("c", Some("gone"), "Bash"), 4);
        t.fold(Event::ToolEnd { id: "b".into(), failed: true, output: None }, 5);
        t.fold(Event::Compaction, 6);
        let said = read(&m, 1);
        assert!(!said.to_string().contains("not sent"), "{said}");
        assert_eq!(
            (&said["task"], &said["run"], &said["mode"], &said["cut"]),
            (&json!(1), &json!(3), &json!("chat"), &json!(false))
        );
        let rows = said["rows"].as_array().unwrap();
        let id = |n: usize| rows[n]["id"].clone();
        assert_eq!(rows[0], json!({ "id": id(0), "kind": "assistant", "text": "Shall I?", "streaming": false }));
        let call = |n: usize, tool: &str, mcp: Value, state: &str, parent: Value| json!({ "id": id(n), "kind": "call", "tool": tool, "label": "made up", "mcp": mcp, "state": state, "parent": parent });
        assert_eq!(rows[1], call(1, "Agent", Value::Null, "running", Value::Null));
        assert_eq!(rows[2], call(2, "github/create_issue", json!("github"), "failed", id(1)));
        assert_eq!(rows[3], call(3, "Bash", Value::Null, "running", Value::Null));
        assert_eq!(rows[4], json!({ "id": id(4), "kind": "notice", "text": "The context was compacted." }));
        assert_eq!(rows.len(), 5);
    }

    #[test]
    fn a_task_with_no_agent_yet_has_no_rows_and_no_task_is_not_found() {
        let mut m = asking();
        let new = m.tasks.add("Made up".into(), 1, crate::tasks::State::Captured);
        assert_eq!((&read(&m, new)["rows"], &read(&m, new)["run"]), (&json!([]), &json!(0)));
        let none = m.own_list(&Ask::Conversation(99), 20, &Usage::default());
        assert_eq!(none, Err(Refused::NotFound));
    }

    #[test]
    fn a_passs_first_digits_are_left_out_of_a_part_and_a_whole_text_is_as_it_is() {
        let digits = |n: usize| format!("It is {}", "0123456789abcdef".repeat(4).split_at(n).0);
        let said = |text: &str, streaming: bool, part: bool| {
            let entry = Entry::Assistant { text: Text::new(text), streaming };
            row(&Item { part, ..item(entry) }, &Stamp { rev: 1, parent: None, pictures: 0 })["text"].clone()
        };
        for n in [13, 31, 32, 40, 63] {
            assert_eq!(said(&digits(n), true, false), "It is ", "{n}: still written");
            assert_eq!(said(&digits(n), false, true), "It is ", "{n}: stopped");
            assert_eq!(said(&digits(n), false, false), digits(n), "{n}: whole");
        }
        assert_eq!(said(&digits(12), true, false), digits(12));
        // What goes on from a part: a pass's end.
        let rest = |n: usize| format!("{} is it", "0123456789abcdef".repeat(2).split_at(n).0);
        assert_eq!((said(&rest(13), true, false), said(&rest(13), false, false)), (json!(" is it"), json!(rest(13))));
        assert_eq!(said(&rest(12), true, false), rest(12));
        assert_eq!(said(&format!("{}\r", digits(13)), true, false), "It is ", "looked for in what is given");
        let long = "0".repeat(MAX_TEXT + 1);
        assert_eq!(said(&long, false, false), "", "cut");
        let noted = |note: NoteKind| {
            let text = Text::new(&format!("{} {}", "a word".repeat(700), "0".repeat(40)));
            let said =
                row(&item(Entry::Note { note, text }), &Stamp { rev: 1, parent: None, pictures: 0 })["text"].clone();
            said.as_str().unwrap().ends_with("00")
        };
        assert!(!noted(NoteKind::Subtask), "cut by the runner's reader");
        assert!(noted(NoteKind::Answered { answered: 3, of: 3 }), "your words, whole");

        let mut m = asking();
        let t = &mut m.chat_mut(&Subject::Task(1)).unwrap().transcript;
        t.fold(Event::TextDelta { text: Text::new(&digits(13)) }, 2);
        // A call of a sub-agent in the background, between two of its words.
        t.fold(call("a", None, "Bash"), 3);
        t.fold(Event::Text { text: Text::new(&digits(40)) }, 4);
        t.fold(Event::Exited { code: Some(1), signal: None, details: false }, 5);
        let said = read(&m, 1);
        assert_eq!(said["rows"][1]["text"], "It is ", "never its whole");
        assert_eq!(said["rows"][3]["text"], digits(40), "whole, though its process ended after");
    }

    #[test]
    fn a_reply_tried_again_is_no_longer_written() {
        let mut m = asking();
        let t = &mut m.chat_mut(&Subject::Task(1)).unwrap().transcript;
        t.fold(Event::TextDelta { text: Text::new("It") }, 2);
        t.fold(Event::Error { kind: "overloaded".into(), retrying: true }, 3);
        t.fold(Event::TextDelta { text: Text::new("It is") }, 4);
        t.fold(Event::Text { text: Text::new("It is so.") }, 5);
        let said = read(&m, 1);
        let rows = said["rows"].as_array().unwrap();
        let of = |n: usize| (rows[n]["text"].as_str().unwrap(), rows[n]["streaming"].as_bool());
        assert_eq!((of(1), of(3)), (("It", Some(false)), ("It is so.", Some(false))));
    }

    #[test]
    fn mode_is_where_its_agent_runs_and_a_terminals_rows_are_its_files_read_for_anything() {
        let mut m = asking();
        let subject = Subject::Task(1);
        let key = ("claude".to_string(), "made-up".to_string());
        let link = crate::sessions::Link { runner: key.0.clone(), id: key.1.clone(), state: None };
        m.tasks.get_mut(1).unwrap().session = Some(link);
        let mut file = Transcript::followed(1);
        file.fold(Event::Text { text: Text::new("In a terminal") }, 2);
        m.follows.insert(key, file);
        let said = |m: &Model| (read(m, 1)["mode"].clone(), read(m, 1)["rows"][0]["text"].clone());
        let (chat, terminal) = ((json!("chat"), json!("Shall I?")), (json!("terminal"), json!("In a terminal")));
        let set = |m: &mut Model, shows: View| {
            let (claude, codex) = (Some(vec![]), Some(vec![]));
            m.update(Action::SetAgents { claude, codex, default: None, effort: None, shows });
        };
        set(&mut m, View::Terminal);
        assert_eq!(said(&m), chat, "its process runs here");
        m.chat_mut(&subject).unwrap().transcript.live = false;
        m.agents = vec![subject.clone()];
        set(&mut m, View::Native);
        assert_eq!(said(&m), terminal, "its agent runs in one");
        let file = std::mem::take(&mut m.follows);
        assert_eq!(
            (&read(&m, 1)["mode"], &read(&m, 1)["rows"]),
            (&json!("terminal"), &json!([])),
            "not the chat before"
        );
        m.follows = file;
        m.agents.clear();
        assert_eq!(said(&m), chat, "where it would start");
        m.tasks.get_mut(1).unwrap().session.as_mut().unwrap().state = Some(crate::tasks::State::Running);
        assert_eq!(said(&m), terminal, "its session is at work elsewhere");
        m.tasks.get_mut(1).unwrap().session.as_mut().unwrap().state = None;
        m.chats.clear();
        assert_eq!(
            said(&m),
            (json!("chat"), json!("In a terminal")),
            "no record since a restart: what a city has read"
        );
    }

    #[test]
    fn an_act_refused_says_so_and_acts_are_after_their_calls_as_shown() {
        let mut m = asking();
        let t = &mut m.chat_mut(&Subject::Task(1)).unwrap().transcript;
        let what = crate::agent_mode::AppUse::Click;
        for (id, refused) in [("a", None), ("b", Some("Made-up reason.".to_string()))] {
            t.fold(call(id, None, "ottospace_task/app_press"), 2);
            t.app_used(
                Notice::AppUsed { what, app: "Mail".into(), pane: 3, refused, at: 0, picture: None },
                "made up",
                false,
                2,
            );
        }
        let said = read(&m, 1);
        let rows = said["rows"].as_array().unwrap();
        let kinds: Vec<_> = rows.iter().map(|row| row["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["assistant", "call", "call", "notice", "notice"]);
        assert!(!rows[3]["text"].as_str().unwrap().contains("refused"));
        assert!(rows[4]["text"].as_str().unwrap().ends_with(" Mail: refused. Made-up reason."), "{said}");
    }

    #[test]
    fn a_first_message_not_sent_is_no_row_and_taloplexs_own_words_are_no_agents() {
        let mut m = asking();
        let new = m.tasks.add("Not sent".into(), 1, crate::tasks::State::Captured);
        m.update(Action::TaskTalk { id: new }.sent_by(Origin::User));
        assert!(m.chat(&Subject::Task(new)).is_some_and(|chat| chat.transcript.preview));
        assert_eq!(read(&m, new)["rows"], json!([]));

        let kind = |ours| {
            let (name, text) = (Text::new("Taloplex"), Text::new("Sum it up"));
            let entry = Entry::Peer { name, text, msg: None, ours };
            row(&item(entry), &Stamp { rev: 1, parent: None, pictures: 0 })["kind"].clone()
        };
        assert_eq!((kind(true), kind(false)), (json!("notice"), json!("peer")));
    }
}
