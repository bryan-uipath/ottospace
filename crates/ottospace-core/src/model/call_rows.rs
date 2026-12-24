//! The ottospace tools whose calls are drawn as what they did, not as a call: the one table
//! (`SPECIAL`) that the grouping, the session readers, both drawings and the click ask. A new tool is an
//! entry here, and a `Go` if a click on its row goes somewhere.

use serde::Serialize;

use super::{Action, Effect, Kind, Model, PaneId, web};
use crate::ax_web::same_address;
use crate::layout::Axis;
use crate::sessions::Found;
use crate::talk::Subject;
use crate::tasks::{Group, State, TaskId};
use crate::transcript::{Call, Entry, Item, clean, cut};

/// A message's other end has no conversation to open here.
pub const NOT_HERE: &str = "That session is not one of your repositories', or is hidden";

pub(crate) const USERS_ALONE: &str = "only the user goes where a call's row leads";

/// Which half of a call its row is read from, kept whole for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeps {
    Input,
    Reply,
}

/// A tool whose call is its own row, never folded in a run of calls.
pub struct Special {
    /// As each runner's transcript names it (`station::tool_label`).
    pub tool: &'static str,
    pub keeps: Keeps,
    /// Where a click on its row goes, from what it keeps; `None`: its row is drawn by its own module.
    pub go: Option<fn(&str) -> Option<Go>>,
}

const SPECIAL: &[Special] = &[
    Special { tool: crate::evidence::TOOL, keeps: Keeps::Reply, go: None },
    Special { tool: crate::drafts::TOOL, keeps: Keeps::Reply, go: None },
    Special { tool: crate::memory::TOOL, keeps: Keeps::Input, go: None },
    Special { tool: "ottospace_task/open_file", keeps: Keeps::Input, go: Some(file) },
    Special { tool: "ottospace_task/web_open", keeps: Keeps::Input, go: Some(page) },
    Special { tool: "ottospace_task/task_new", keeps: Keeps::Reply, go: Some(task) },
    Special { tool: "ottospace_task/settings_propose", keeps: Keeps::Input, go: Some(setting) },
];

pub fn special(tool: &str) -> Option<&'static Special> {
    SPECIAL.iter().find(|special| special.tool == tool)
}

/// Where a click on a call's row, or on a message's heading, goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    /// The pane it opened: focused while it is there, else opened again.
    Pane(Opened),
    /// The task it filed: its conversation.
    Task(TaskId),
    /// The session a message is to or from: its task's conversation, else its own. `found`: as the
    /// shell read it, for one no list has.
    Session { runner: String, id: String, found: Option<Box<Found>> },
    /// Whoever sent message `msg`: the shell reads the session files for it, then goes to that `Session`.
    Sender { name: String, msg: String },
    /// The setting it proposed, as JSON text: nowhere, its question is at the foot (`foot_rows`).
    Setting { key: String, value: String },
}

/// What a call opened. `page`: the shell's word that the file draws as a web page.
#[derive(Clone, Debug, PartialEq)]
pub enum Opened {
    File { path: String, page: bool },
    Web { url: String, profile: Option<String> },
}

/// A call's row that opened, filed or proposed something, as both drawings show it.
#[derive(Clone, Debug, PartialEq, Hash, Serialize)]
pub struct Link {
    pub mark: &'static str,
    /// `Opened out/report.html`: the agent's words in it are data.
    pub label: String,
    /// How it stands now, at the right: `open`, `Reopen`.
    pub said: &'static str,
    /// `said` is something to do: drawn bright.
    pub lit: bool,
    /// A click takes it somewhere: a setting's row says how it stands, no more.
    pub goes: bool,
}

/// Where `item`'s row goes. `None`: an ordinary call, one that failed or still runs, or nowhere.
pub fn go(item: &Item) -> Option<Go> {
    let Entry::Tool { tool, state: Call::Done, detail, output, .. } = &item.entry else { return None };
    let special = special(tool)?;
    let kept = match special.keeps {
        Keeps::Input => detail,
        Keeps::Reply => output.as_ref()?,
    };
    special.go?(kept.text())
}

/// `open_file`: Codex keeps its input's JSON, Claude Code the path alone (`glance::call_detail`).
fn file(input: &str) -> Option<Go> {
    let json: Option<serde_json::Value> = serde_json::from_str(input).ok();
    let path = json.as_ref().map_or(Some(input), |json| json["path"].as_str());
    let path = path.filter(|path| crate::viewer::sound(path))?;
    Some(Go::Pane(Opened::File { path: path.into(), page: false }))
}

/// `web_open`: its address as the call read it (`ax_web::agent_address`): `localhost:3000` too, never a file.
fn page(input: &str) -> Option<Go> {
    let json: serde_json::Value = serde_json::from_str(input).ok()?;
    let url = web::address(json["url"].as_str()?).filter(|url| web::web_url(url).is_some())?;
    Some(Go::Pane(Opened::Web { url, profile: json["profile"].as_str().and_then(web::profile_name) }))
}

/// `task_new`: the task its reply says it filed.
fn task(reply: &str) -> Option<Go> {
    let id = crate::evidence::in_reply(reply, &|reply| reply.get("task")?["id"].as_u64())?;
    Some(Go::Task(id.try_into().ok()?))
}

/// `settings_propose`: a key an agent may propose, and its value.
fn setting(input: &str) -> Option<Go> {
    let json: serde_json::Value = serde_json::from_str(input).ok()?;
    let key = json["key"].as_str().filter(|key| crate::setting_ask::PROPOSABLE.contains(key))?;
    Some(Go::Setting { key: key.into(), value: json.get("value")?.to_string() })
}

/// How a task stands, by its group in the inbox.
fn stands(state: State) -> &'static str {
    match state.group() {
        Some(Group::Captured) => "not started",
        Some(Group::Running) => "running",
        Some(Group::Sleeping) => "sleeping",
        Some(Group::NeedsYou) => "needs you",
        Some(Group::OnHold) => "on hold",
        Some(Group::Done) | None => "done",
    }
}

impl Opened {
    /// Its words, cleaned, credential-shaped parts hidden: a path relative to `repo`, an address.
    fn label(&self, repo: Option<&str>) -> String {
        let line = match self {
            Opened::File { path, .. } => crate::gist::path_line(path, repo),
            Opened::Web { url, .. } => crate::secrets::hide(&clean(url)),
        };
        cut(&line, crate::gist::MAX_LINE).to_string()
    }
}

impl Model {
    /// `item`'s row in `subject`'s conversation, if it is one of `go`'s: a file's path relative to `repo`.
    pub fn call_link(&self, subject: &Subject, item: &Item, repo: Option<&str>) -> Option<Link> {
        Some(match go(item)? {
            Go::Pane(opened) => {
                let there = self.opened_pane(&opened).is_some();
                let said = if there { "open" } else { "Reopen" };
                Link { mark: "◫", label: format!("Opened {}", opened.label(repo)), said, lit: !there, goes: true }
            }
            // One dismissed since leads nowhere: an ordinary call.
            Go::Task(id) => {
                let task = self.tasks.live(id)?;
                let name = clean(task.shown_name(self.briefing.names));
                let label = format!("Filed “{}”", cut(&name, crate::gist::MAX_LINE));
                Link { mark: "○", label, said: stands(task.shown()), lit: false, goes: true }
            }
            Go::Setting { key, value } => {
                // Waiting, it is drawn here only in a sub-agent's view (`held_at_foot`).
                let waits = subject.task().is_some_and(|task| self.setting_asks.waits(task, &key, &value));
                let said = if waits { "waiting for you" } else { "settled" };
                Link { mark: "◇", label: format!("Proposed {key}"), said, lit: false, goes: false }
            }
            // A message's (`message_go`): no call's.
            Go::Session { .. } | Go::Sender { .. } => return None,
        })
    }

    /// `CallGo`: the user's click on a call's row or a message's heading.
    pub(super) fn call_go(&mut self, go: Go, effects: &mut Vec<Effect>) {
        match go {
            Go::Pane(opened) => self.reopen(opened, effects),
            Go::Task(id) if self.tasks.there(id).is_some() => self.talk_to(Subject::Task(id), false, effects),
            Go::Session { runner, id, found } => self.session_go(runner, id, found, effects),
            Go::Task(_) | Go::Setting { .. } | Go::Sender { .. } => {}
        }
    }

    /// Where a click on a message between agents goes: who sent it, or in its sender's
    /// conversation, whom it is to. `None`: no message, or one that leads nowhere.
    pub fn message_go(&self, subject: &Subject, item: &Item) -> Option<Go> {
        let task = |id: TaskId| self.tasks.there(id).map(|task| Go::Task(task.id));
        match &item.entry {
            Entry::User { text, .. } => task(crate::drafts::received(text.text())?.from),
            Entry::Peer { name, msg, .. } => Some(Go::Sender { name: name.text().into(), msg: msg.clone()? }),
            Entry::Tool { tool, state: Call::Done, output: Some(output), .. } if tool == crate::drafts::TOOL => {
                match &crate::chat_page::drafted(self, subject, output)?.given.to {
                    Subject::Task(id) => task(*id),
                    Subject::Session { runner, id } => {
                        Some(Go::Session { runner: runner.clone(), id: id.clone(), found: None })
                    }
                }
            }
            _ => None,
        }
    }

    /// The conversation of session `id`: its task's, if one has it.
    fn session_go(&mut self, runner: String, id: String, found: Option<Box<Found>>, effects: &mut Vec<Effect>) {
        if let Some(task) = self.session_task(&runner, &id) {
            return self.talk_to(Subject::Task(task), false, effects);
        }
        let subject = Subject::Session { runner: runner.clone(), id: id.clone() };
        // As the shell read it: no list may have it. In use, it is watched; ended, its past is read
        // as History's look.
        let ended = found.as_ref().is_some_and(|found| !self.in_use(found));
        if let Some(found) = found {
            let list = if ended { &mut self.history.listed } else { &mut self.found };
            let all = std::mem::take(list).into_iter().chain([*found]).collect();
            match ended {
                // History's own order: newest first.
                true => self.history.set(self.history.on, all),
                false => self.found = crate::sessions::kept(all),
            }
        }
        let open = if ended { Action::HistoryOpen { runner, id } } else { Action::SessionOpen { runner, id } };
        self.act(open, effects);
        if self.talk.as_ref().is_none_or(|talk| talk.task != subject) {
            effects.push(Effect::Notice { text: NOT_HERE.into() });
        }
    }
    /// The pane showing `opened`, one on show first; not a closing workspace's, nor a file's diff.
    pub fn opened_pane(&self, opened: &Opened) -> Option<PaneId> {
        self.pane_where(|pane| match (opened, &pane.kind) {
            (Opened::File { path, .. }, Kind::File { path: of }) => {
                of == path && !self.viewers.get(&pane.id).is_some_and(|view| view.diff)
            }
            (Opened::File { path, .. }, Kind::Web { url, .. }) => web::file_path(url).as_deref() == Some(path),
            (Opened::Web { url, profile }, Kind::Web { url: now, profile: of }) => {
                // Where its first load landed is still its page: a redirect, not the user gone elsewhere.
                let landed = self.agent.landed.get(&pane.id);
                let asked = landed.filter(|(_, at)| at == now).map_or(now, |(asked, _)| asked);
                of == profile && (same_address(now, url) || same_address(asked, url))
            }
            _ => false,
        })
    }

    /// Its pane focused, else a new one beside the focused pane.
    fn reopen(&mut self, opened: Opened, effects: &mut Vec<Effect>) {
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
            Opened::File { path, page } => match web::address(&path).filter(|_| page) {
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
    use crate::model::Origin;
    use crate::transcript::Text;

    fn file(path: &str) -> Opened {
        Opened::File { path: path.into(), page: false }
    }

    fn web(url: &str, profile: Option<&str>) -> Opened {
        Opened::Web { url: url.into(), profile: profile.map(Into::into) }
    }

    #[test]
    fn a_call_says_what_it_opened() {
        let of = |tool: &str, input: &str| {
            let go = special(&format!("ottospace_task/{tool}")).and_then(|special| special.go?(input));
            go.and_then(|go| if let Go::Pane(opened) = go { Some(opened) } else { None })
        };
        assert_eq!(of("open_file", r#"{"path":"/w/app/a.html","tab":true}"#), Some(file("/w/app/a.html")));
        assert_eq!(of("open_file", "/w/app/a.html"), Some(file("/w/app/a.html")), "Claude Code's: the path alone");
        assert_eq!(of("open_file", r#"{"path":"a.html"}"#), None, "not absolute");
        let page = "https://example.com/a";
        assert_eq!(
            of("web_open", r#"{"url":"https://example.com/a","profile":"Work"}"#),
            Some(web(page, Some("work")))
        );
        assert_eq!(of("web_open", r#"{"url":"localhost:3000"}"#), Some(web("http://localhost:3000", None)));
        assert_eq!(of("web_open", r#"{"url":"file:///etc/passwd"}"#), None);
        assert_eq!(of("web_open", r#"{"url":"javascript:alert(1)"}"#), None);
        assert_eq!(of("web_open", r#"{"url":"https://exa"#), None, "cut");
        assert_eq!(file("/w/app/out/a.html").label(Some("/w/app")), "out/a.html");
    }

    #[test]
    fn a_closed_pane_opens_again_and_an_open_one_is_focused() {
        let page = web("https://example.com", Some("work"));
        let html = Opened::File { path: "/w/app/a.html".into(), page: true };
        for opened in [file("/w/app/a.md"), html, page] {
            let mut m = Model::default();
            let from = m.focused;
            let count = m.panes.len();
            let again = Action::CallGo { go: Go::Pane(opened.clone()) };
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
        m.update(Action::CallGo { go: Go::Pane(web("https://example.com/a", None)) });
        assert_eq!(m.opened_pane(&web("https://example.com/a", Some("work"))), None);
        assert!(m.opened_pane(&web("https://Example.com/a", None)).is_some());
        assert_eq!(m.opened_pane(&web("https://example.com/a/", None)), None, "another page");
    }

    #[test]
    fn a_page_redirected_as_it_loads_is_still_the_calls_until_the_user_leaves_it() {
        let mut m = Model::default();
        let call = web("http://example.com/start", None);
        m.update(Action::CallGo { go: Go::Pane(call.clone()) });
        let pane = m.opened_pane(&call).expect("its pane");
        let mut at = |url: &str| {
            m.update(Action::WebAt { pane, url: url.into() }.sent_by(Origin::System));
            m.opened_pane(&call)
        };
        assert_eq!(at("https://example.com/login"), Some(pane), "a redirect");
        assert_eq!(at("https://example.com/other"), None, "the user went on");
    }

    fn call(tool: &str, input: &str, reply: &str) -> Item {
        let mut t = crate::transcript::Transcript::default();
        let (tool, id) = (format!("ottospace_task/{tool}"), "a".to_string());
        t.fold(
            crate::transcript::Event::ToolStart {
                id: id.clone(),
                parent: None,
                station: crate::activity::Station::Mcp,
                label: tool.clone(),
                tool,
                detail: Text::new(input),
                diff: None,
                gist: None,
            },
            1,
        );
        t.fold(crate::transcript::Event::ToolEnd { id, failed: false, output: Some(Text::new(reply)) }, 2);
        t.items().next().cloned().expect("the call")
    }

    #[test]
    fn a_task_filed_says_how_it_stands_and_a_click_opens_it() {
        let mut m = Model::default();
        m.update(Action::TaskAdd {
            title: "fix zoom".into(),
            priority: 3,
            state: State::Running,
            tab: None,
            assign: Default::default(),
        });
        let id = m.tasks.list[0].id;
        let filed = call("task_new", r#"{"line":"fix zoom"}"#, &format!(r#"{{"ok":true,"task":{{"id":{id}}}}}"#));
        let link = m.call_link(&Subject::Task(id), &filed, None).expect("a row");
        assert_eq!((link.label.as_str(), link.said), ("Filed “fix zoom”", "running"));
        let go = go(&filed).expect("the task");
        m.update(Action::CallGo { go: go.clone() }.sent_by(Origin::Socket));
        assert!(m.talk.is_none(), "a client's opens nothing");
        m.update(Action::CallGo { go });
        assert_eq!(m.talk.as_ref().map(|talk| talk.task.clone()), Some(Subject::Task(id)));
        // As Codex's file has it.
        let headed = format!("Wall time: 0.01 seconds\nOutput:\n{{\"ok\":true,\"task\":{{\"id\":{id}}}}}");
        assert_eq!(super::go(&call("task_new", "{}", &headed)), Some(Go::Task(id)));
        m.update(Action::TaskDismiss { id });
        assert_eq!(m.call_link(&Subject::Task(id), &filed, None), None, "dismissed: an ordinary call");
    }

    /// Another session's message leads to its sender: its task's conversation, else its own, listed
    /// or not; the user's click alone. One with no id leads nowhere.
    #[test]
    fn a_messages_heading_opens_its_senders_conversation() {
        let mut m = Model::in_workspace();
        for title in ["fix zoom", "review it"] {
            m.update(Action::TaskAdd {
                title: title.into(),
                priority: 3,
                state: State::Running,
                tab: None,
                assign: Default::default(),
            });
        }
        let (of, sender) = (m.tasks.list[0].id, m.tasks.list[1].id);
        let link = crate::sessions::Link { runner: "claude".into(), id: "s-task".into(), state: None };
        m.tasks.get_mut(sender).expect("the task").session = Some(link);
        let mut t = crate::transcript::Transcript::default();
        for msg in [Some("m-1".to_string()), None] {
            t.fold(crate::transcript::Event::Peer { name: Text::new("oak-d0"), text: Text::new("hi"), msg }, 1);
        }
        let rows: Vec<_> = t.items().map(|item| m.message_go(&Subject::Task(of), item)).collect();
        assert_eq!(rows, [Some(Go::Sender { name: "oak-d0".into(), msg: "m-1".into() }), None]);

        let to = |id: &str, found: Option<Found>| Action::CallGo {
            go: Go::Session { runner: "claude".into(), id: id.into(), found: found.map(Box::new) },
        };
        let on_show = |m: &Model| m.talk.as_ref().map(|talk| talk.task.clone());
        m.update(to("s-task", None).sent_by(Origin::Socket));
        assert_eq!(on_show(&m), None, "a client's opens nothing");
        m.update(to("s-task", None));
        assert_eq!(on_show(&m), Some(Subject::Task(sender)));
        // A terminal's session no list has: said, unless the shell read it.
        let nowhere = Effect::Notice { text: NOT_HERE.into() };
        assert!(m.update(to("s-own", None)).contains(&nowhere));
        assert_eq!(on_show(&m), Some(Subject::Task(sender)));
        let read =
            |id: &str, held| Some(Found { held, ..crate::model::tests::session("claude", id, "/code/app", false, 1) });
        let own = |id: &str| Some(Subject::Session { runner: "claude".into(), id: id.into() });
        // In use or ended, its words are read.
        for (id, held) in [("s-own", true), ("s-ended", false)] {
            assert!(!m.update(to(id, read(id, held))).contains(&nowhere));
            assert_eq!(on_show(&m), own(id));
            assert_eq!(m.watch_target().map(|(watched, ..)| watched), own(id), "{id}");
        }
        // History stays newest first, one at work or not (seed 93).
        let at = |id: &str, active, at| crate::model::tests::session("claude", id, "/code/app", active, at);
        let listed = vec![at("s-new", false, 9), at("s-old-active", true, 2)];
        m.update(Action::SetHistory { on: true, listed }.sent_by(Origin::System));
        m.update(to("s-mid", Some(at("s-mid", false, 5))));
        let listed: Vec<_> = m.history.listed.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(listed, ["s-new", "s-mid", "s-old-active"]);
        // A session its task ran before is the task's; a dismissed task's is no task's.
        let work = crate::progress::Work { runner: "claude".into(), session: "s-old".into(), ..Default::default() };
        m.tasks.get_mut(sender).expect("the task").work.push(work);
        m.update(to("s-old", None));
        assert_eq!(on_show(&m), Some(Subject::Task(sender)));
        m.update(Action::TaskTalk { id: of });
        m.update(Action::TaskDismiss { id: sender });
        assert!(m.update(to("s-task", None)).contains(&nowhere));
        assert_eq!(on_show(&m), Some(Subject::Task(of)), "where the user was");
    }

    /// While it waits, its question is at the foot, not at its place; answered, a row says settled.
    #[test]
    fn a_setting_proposed_waits_at_the_foot_and_is_settled_after() {
        use crate::chat_page::{foot_rows, held_at_foot};
        let mut m = Model::in_workspace();
        m.update(Action::TaskAdd {
            title: "t".into(),
            priority: 1,
            state: State::Triaged,
            tab: None,
            assign: Default::default(),
        });
        let task = m.tasks.list[0].id;
        let of = Subject::Task(task);
        crate::model::tests::started(&mut m, Action::TaskTalk { id: task });
        let proposed = call("settings_propose", r#"{"key":"opacity","value":0.8,"why":"w"}"#, r#"{"ok":true}"#);
        let link = |m: &Model| m.call_link(&of, &proposed, None);
        let said = |m: &Model| link(m).map(|link| (link.label, link.said));
        assert_eq!(said(&m), Some(("Proposed opacity".into(), "settled")));
        assert!(link(&m).is_some_and(|link| !link.goes), "a click takes it nowhere");
        assert!(foot_rows(&m, &of).is_empty() && !held_at_foot(&m, &of, &proposed));
        let propose = |m: &mut Model, value: &str| {
            let (key, value, why) = ("opacity".to_string(), value.to_string(), "w".to_string());
            let action = Action::SettingPropose { task, key, value, why, current: Some("1".into()), now: 1 };
            m.update(action.sent_by(Origin::Socket));
        };
        propose(&mut m, "0.8");
        let rows = foot_rows(&m, &of);
        let asks = rows[0].asks.clone();
        assert_eq!((rows[0].text.as_str(), asks.why.as_str(), asks.id), ("Now: 1\nProposed: 0.8", "w", 1));
        assert!(held_at_foot(&m, &of, &proposed));
        assert_eq!(link(&m).map(|link| link.said), Some("waiting for you"));
        assert_eq!(m.call_link(&Subject::Task(9), &proposed, None).map(|link| link.said), Some("settled"), "another's");
        // Never a client's, nor a stale revision's, nor with its conversation closed.
        assert!(m.update(Action::SettingAccept { revision: 1 }.sent_by(Origin::Socket)).is_empty());
        propose(&mut m, "0.7");
        m.update(Action::SettingAccept { revision: 1 });
        m.talk.as_mut().expect("shown").open = false;
        m.update(Action::SettingAccept { revision: 2 });
        assert!(m.setting_asks.of(task).is_some(), "not on show: it waits still");
        m.talk.as_mut().expect("shown").open = true;
        let written = m.update(Action::SettingAccept { revision: 2 });
        assert!(written.contains(&Effect::WriteSetting { key: "opacity".into(), value: "0.7".into() }), "{written:?}");
        assert!(foot_rows(&m, &of).is_empty());
        propose(&mut m, "0.8");
        assert!(m.update(Action::SettingDecline { revision: 3 }).is_empty());
        assert_eq!(said(&m), Some(("Proposed opacity".into(), "settled")));
    }
}
