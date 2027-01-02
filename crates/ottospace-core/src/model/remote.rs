//! Remote devices' dev transport (`remote` flag; `docs/ai/remote-devices/plan.md`, "Dev
//! transport"): what a device on the network may do, and the plain views it reads. Pure: the
//! shell serves them and passes each device's request in as `Origin::Remote`.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde::Serialize;

use super::{Action, Effect, Kind, Model, Origin, Owner, PaneId};
use crate::compose;
use crate::talk::Subject;
use crate::tasks::{Group, State, TaskId};
use crate::transcript::{self, Call, Entry, NoteKind, Notice};

mod status;

/// What a device may do. `read`: the views below; `answer`: a question card, or a message to a
/// task's agent; `start`: a new task, its agent started; `control`: type into a terminal (as
/// strong as a shell as the user).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Grants {
    pub read: bool,
    pub answer: bool,
    pub start: bool,
    pub control: bool,
}

/// Why a device's other action is refused.
pub const REFUSED: &str = "a remote device may only read, answer a question card, message, stop or snooze a task, \
                           start a task, or type in a terminal with control";
/// Why a remote action from the user, a client or a timer is refused.
pub const REMOTES_ALONE: &str = "only a remote device sends a remote action";

/// The actions only a device sends.
pub fn sent_by_devices(action: &Action) -> bool {
    matches!(
        action,
        Action::RemoteAnswer { .. }
            | Action::RemoteInput { .. }
            | Action::RemoteMessage { .. }
            | Action::RemoteStop { .. }
            | Action::RemoteSendNow { .. }
            | Action::RemoteSnooze { .. }
            | Action::RemoteTask { .. }
            | Action::RemoteCity { .. }
            | Action::RemoteRoutines
    )
}

/// A device sends only the remote actions its grants name; nobody else sends them.
pub fn refusal(action: &Action, origin: Origin) -> Option<&'static str> {
    match origin {
        Origin::Remote(grants) => match action {
            Action::RemoteAnswer { .. }
            | Action::RemoteMessage { .. }
            | Action::RemoteStop { .. }
            | Action::RemoteSendNow { .. }
            | Action::RemoteSnooze { .. }
                if grants.answer =>
            {
                None
            }
            Action::RemoteTask { .. } if grants.start => None,
            Action::RemoteInput { .. } if grants.control => None,
            Action::RemoteCity { .. } | Action::RemoteRoutines if grants.read => None,
            _ => Some(REFUSED),
        },
        _ if sent_by_devices(action) => Some(REMOTES_ALONE),
        _ => None,
    }
}

/// Why a device's answer or input does nothing, as the transport says it (404, 409, 422).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No such task, card or terminal.
    NotFound,
    /// The card is no longer the one asked: answered, withdrawn, or another first.
    Stale,
    /// The answers do not fit the card's questions.
    Invalid,
    /// A message with no words.
    Empty,
    /// The task's conversation runs in a terminal: type there.
    Terminal,
    /// The task's agent cannot start here: its session is at work elsewhere, say.
    NoAgent,
    /// The new worktree chosen for the task cannot be made now: nothing starts it elsewhere.
    NoWorktree,
    /// The task's agent is stopping: nothing restarts it for a device. Ask again once it has.
    Stopping,
    /// The task's queue has no room for it.
    Full,
    /// The task is done: only the user opens it again.
    Done,
    /// The task is filed to start at a time: only the user changes it.
    Timed,
    /// No turn runs: nothing to stop.
    Idle,
    /// Nothing to send now: no queue, a card waits, or its agent does not run.
    Unqueued,
    /// The task's agent asks nothing (`bypassPermissions`, or an armed routine's run that asks
    /// for it): telling it what to do is as strong as a shell, a device's only with `control`.
    Unasked,
}

/// A task as a device lists it: the inbox's row.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TaskRow {
    pub id: TaskId,
    pub title: String,
    pub group: Group,
    pub state: State,
    pub priority: u8,
    pub project: Option<String>,
    pub repo: Option<String>,
    /// Its `@agent` tag, as typed.
    pub agent: Option<String>,
    /// `claude`, `codex`: who runs or would run it.
    pub runner: Option<String>,
    /// What its native agent does now: the call it waits on, `Working`, or null while no turn runs.
    pub doing: Option<String>,
    /// The ticket of the question card it waits on, if one.
    pub card: Option<u64>,
    /// A needs line shows: `GET tasks/<id>/brief` gives its words.
    pub needs: bool,
    /// Where it runs or would, as the Machine view has it.
    pub machine: String,
    /// When it was filed, its agent first started, it was last done, and its agent wakes: ms since 1970.
    pub filed: Option<u64>,
    pub started: Option<u64>,
    pub finished: Option<u64>,
    pub wakes: Option<u64>,
}

/// A question card, with its questions: what a device answers.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Card {
    /// Whose agent asks: an answer names it.
    pub task: TaskId,
    /// The task it shows under: its own, or the one it is a member of.
    pub host: TaskId,
    /// Which ask of its agent's run this is; `run` says which run (`Chat::run`). An answer names both.
    pub ticket: u64,
    pub run: u64,
    /// Its host's title.
    pub title: String,
    pub since: u64,
    pub questions: Vec<Question>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Question {
    pub header: String,
    pub question: String,
    /// Several options may be picked.
    pub multi: bool,
    pub options: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choice {
    pub label: String,
    pub description: String,
}

/// A task's conversation, as its drawer folds it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Conversation {
    pub task: TaskId,
    /// It runs in ottospace's native view: else it runs in a terminal and has no entries here.
    pub native: bool,
    /// Its process runs.
    pub live: bool,
    pub doing: Option<String>,
    pub entries: Vec<Line>,
    /// The composer's text on the Mac, as the user left it.
    pub draft: String,
    /// The messages waiting for the agent, in the order they go: one held for its start first
    /// (`id` null), then its task's queue.
    pub queued: Vec<Waiting>,
    /// The queue waits for the user's ↵ (they stopped the turn, or it was read back at a restart).
    pub held: bool,
}

/// A message waiting for its agent.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Waiting {
    pub id: Option<u64>,
    pub text: String,
}

/// One row of a conversation. A run of calls is one `tools` row, as the drawer groups them.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Line {
    User {
        text: String,
        /// The tags its task took from the line it was filed from (`>app`, `@opus`), out of
        /// `text`: the first message's pills, as the Mac draws them (`compose::parts`).
        #[serde(skip_serializing_if = "Vec::is_empty")]
        tags: Vec<String>,
    },
    Assistant {
        text: String,
        streaming: bool,
    },
    Tool {
        tool: String,
        label: String,
        state: Call,
    },
    /// `group`: what `remote_tool_calls` reads its calls by.
    Tools {
        group: u64,
        title: Option<String>,
        calls: usize,
        running: usize,
        failed: usize,
    },
    Note {
        text: String,
    },
    Notice {
        notice: Notice,
    },
}

/// The most characters of a call's output a device is given: its start.
pub const MAX_CALL_OUTPUT: usize = 400;

/// A `tools` row's calls, as the drawer's open group lists them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ToolCalls {
    pub task: TaskId,
    pub group: u64,
    pub title: Option<String>,
    pub calls: Vec<ToolCall>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ToolCall {
    pub tool: String,
    pub label: String,
    pub state: Call,
    /// A sub-agent's call, under the call before it that is not.
    pub sub: bool,
    /// What it gave back, as the drawer shows it (`transcript::details`); null: none kept (only
    /// a command's is). Whole until `ToolCalls::cut`.
    pub output: Option<String>,
    /// More output than given.
    pub output_cut: bool,
}

impl ToolCalls {
    /// Each output cut to its start (`MAX_CALL_OUTPUT`). After the shell hid what it hides in
    /// the whole of it: a pass the cut crosses would no longer be found.
    pub fn cut(&mut self) {
        for call in &mut self.calls {
            let Some(output) = &mut call.output else { continue };
            if let Some((at, _)) = output.char_indices().nth(MAX_CALL_OUTPUT) {
                output.truncate(at);
                call.output_cut = true;
            }
        }
    }
}

/// A task's workspace: its panes in reading order, each a stack of tabs.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Workspace {
    pub task: TaskId,
    pub name: String,
    /// The tab with the keyboard in it, while it has one.
    pub focused: Option<PaneId>,
    pub panes: Vec<PaneView>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PaneView {
    /// The tab on show.
    pub shown: PaneId,
    pub tabs: Vec<TabView>,
}

/// One tab of a pane. The shell adds a terminal's title and screen.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TabView {
    pub id: PaneId,
    /// `terminal`, `conversation`, `web`, or another kind's name (`app`, `file`, ...).
    pub kind: &'static str,
    pub title: String,
    /// A conversation's task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    /// A web page's address, its query and fragment cut (they may carry a token).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// `https://example.com/a?token=1#x` is `https://example.com/a`; `user:pass@` is cut too.
fn bare_url(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or_default();
    // `https://user:pass@host/p`: the sign-in goes too.
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let host_end = rest.find('/').unwrap_or(rest.len());
            let from = rest[..host_end].rfind('@').map_or(0, |at| at + 1);
            format!("{scheme}://{}", &rest[from..])
        }
        None => url.to_string(),
    }
}

/// A terminal cell's colour (`0xRRGGBB`) as one of the few a device draws: `default`, `dim`,
/// `red`, `yellow`, `green`, `cyan`, `blue`, `magenta`. Greys by how light they are, the rest by hue.
pub fn tone(rgb: u32) -> &'static str {
    let [r, g, b] = [rgb >> 16 & 0xff, rgb >> 8 & 0xff, rgb & 0xff].map(|c| c as f32 / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 0.15 {
        return if (max + min) / 2. < 0.55 { "dim" } else { "default" };
    }
    let hue = match max {
        _ if max == r => 60. * ((g - b) / (max - min)).rem_euclid(6.),
        _ if max == g => 60. * ((b - r) / (max - min) + 2.),
        _ => 60. * ((r - g) / (max - min) + 4.),
    };
    match hue {
        h if !(20. ..330.).contains(&h) => "red",
        h if h < 75. => "yellow",
        h if h < 155. => "green",
        h if h < 200. => "cyan",
        h if h < 260. => "blue",
        _ => "magenta",
    }
}

/// One of a terminal's 16 colours by its place, whatever a theme makes it: a light theme's text is no `dim`.
pub fn ansi_tone(index: u8) -> &'static str {
    ["dim", "red", "green", "yellow", "blue", "magenta", "cyan", "default"][index as usize % 8]
}

pub(super) fn hash(value: &impl Serialize) -> u64 {
    let mut hasher = DefaultHasher::new();
    serde_json::to_string(value).unwrap_or_default().hash(&mut hasher);
    hasher.finish()
}

impl Model {
    /// What a native agent's turn does now: the call it waits on, else `Working`.
    fn remote_doing(&self, task: TaskId) -> Option<String> {
        let turn = self.chat(&Subject::Task(task))?.transcript.turn.as_ref()?;
        if let Some(worker) = self.away_worker(&Subject::Task(task)) {
            return Some(format!("Waiting for {}", worker.name));
        }
        Some(crate::working::waits_on(turn.tool.as_deref()).unwrap_or_else(|| "Working".into()))
    }

    /// The question card task `task` waits on: its ticket.
    fn remote_card(&self, task: TaskId) -> Option<u64> {
        let chat = self.chat(&Subject::Task(task))?;
        let front = chat.transcript.cards.front()?;
        (chat.transcript.live && chat.form().is_some_and(|f| f.panes.is_empty())).then_some(front.ticket)
    }

    /// The names a device's new task may take as its `repo`: the listed repositories and their
    /// worktrees, as the box's `>` picker lists them, each once.
    pub fn remote_repos(&self) -> Vec<String> {
        let mut names: Vec<String> = self.repo_names().map(|(name, _)| name.to_string()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The Tasks inbox, in its order and groups.
    pub fn remote_tasks(&self) -> Vec<TaskRow> {
        let row = |(group, task): (Group, &crate::tasks::Task)| TaskRow {
            id: task.id,
            title: task.title.clone(),
            group,
            state: task.shown(),
            priority: task.priority,
            project: task.project.clone(),
            repo: task.repo.clone(),
            agent: task.agent.clone(),
            runner: self.runner_of(&Subject::Task(task.id)).map(|runner| runner.name().to_string()),
            doing: self.remote_doing(task.id),
            card: self.remote_card(task.id),
            needs: self.needs_line(task.id).is_some(),
            machine: self.machine_of(task).unwrap_or(super::pickers::HERE).to_string(),
            filed: task.created,
            started: task.started_at,
            finished: task.finished_at,
            wakes: task.wakes_in(group),
        };
        self.task_inbox().into_iter().map(row).collect()
    }

    /// The question cards waiting on the user, in ⌘J's order, with their questions.
    pub fn remote_cards(&self) -> Vec<Card> {
        let card = |waiting: super::needs::Waiting| {
            let host = self.tasks.host(waiting.task);
            let form = self.chat(&Subject::Task(waiting.task))?.form().filter(|f| f.panes.is_empty())?;
            let questions = form.questions.iter().map(|q| Question {
                header: q.header.text().to_string(),
                question: q.question.text().to_string(),
                multi: q.multi,
                options: (q.options.iter())
                    .map(|o| Choice {
                        label: o.label.text().to_string(),
                        description: o.description.text().to_string(),
                    })
                    .collect(),
            });
            Some(Card {
                task: waiting.task,
                host,
                ticket: waiting.ticket,
                run: self.chat(&Subject::Task(waiting.task))?.run,
                title: self.named(&Subject::Task(host)),
                since: waiting.since,
                questions: questions.collect(),
            })
        };
        self.cards_waiting().into_iter().filter_map(card).collect()
    }

    /// The calls of task `task`'s `tools` row `group` (`Line::Tools::group`), their outputs whole
    /// (`ToolCalls::cut`); `None`: no such task, or no group starts there now (read the
    /// conversation again).
    pub fn remote_tool_calls(&self, task: TaskId, group: u64) -> Option<ToolCalls> {
        self.tasks.get(task)?;
        let chat = self.chat(&Subject::Task(task))?;
        // A preview (`settle_preview`) is nothing said yet.
        let items = transcript::drawn(chat.transcript.items().filter(|_| !chat.transcript.preview).collect());
        let groups = transcript::groups(&items, |_| false);
        let found = groups.iter().find(|found| items[found.items.start].id == group)?;
        let call = |item: &&transcript::Item| {
            let Entry::Tool { parent, tool, label, state, task, output, .. } = &item.entry else { return None };
            Some(ToolCall {
                tool: tool.clone(),
                label: label.clone(),
                state: state.with(*task),
                sub: parent.is_some(),
                // As the drawer's open row: escapes out, credential-shaped lines hidden.
                output: output.as_ref().map(|output| transcript::details(output.text())),
                output_cut: false,
            })
        };
        let calls = items[found.items.clone()].iter().filter_map(call).collect();
        Some(ToolCalls { task, group, title: found.title.clone(), calls })
    }

    /// Task `task`'s conversation; `None`: no such task.
    pub fn remote_conversation(&self, task: TaskId) -> Option<Conversation> {
        self.tasks.get(task)?;
        let Some(chat) = self.chat(&Subject::Task(task)) else {
            let queued = self.remote_waiting(None, task);
            // A queue read back after a restart is held (`new_chat`).
            let (draft, held, entries) = (String::new(), !queued.is_empty(), Vec::new());
            // Native by its view, as `remote_message_check` asks: no agent has run yet.
            let native = self.talk_view(&Subject::Task(task)) == transcript::View::Native;
            return Some(Conversation { task, native, live: false, doing: None, entries, draft, queued, held });
        };
        let items = transcript::drawn(chat.transcript.items().collect());
        let groups = transcript::groups(&items, |_| false);
        let mut entries = Vec::new();
        let mut at = 0;
        while at < items.len() {
            if let Some(group) = groups.iter().find(|group| group.items.start == at) {
                let count = |call: Call| group.calls.iter().filter(|c| **c == call).count();
                let (running, failed) = (count(Call::Running), count(Call::Failed));
                let title = group.title.clone();
                // Its first row's id: the same for as long as the group starts there.
                let id = items[at].id;
                entries.push(Line::Tools { group: id, title, calls: group.calls.len(), running, failed });
                at = group.items.end;
                continue;
            }
            // An agent's message, sent or received: neither a call nor the user's words.
            if let Some(m) = crate::chat_page::message_row(self, &chat.subject, items[at]) {
                let status = m.status.map(|status| format!(" · {status}")).unwrap_or_default();
                entries.push(Line::Note { text: format!("{}{status}: {}", m.who, m.text) });
                at += 1;
                continue;
            }
            let line = match &items[at].entry {
                Entry::User { text, .. } => Some(match chat.asked.as_ref().filter(|(id, _)| *id == items[at].id) {
                    Some((_, parts)) => user_line(parts),
                    None => Line::User { text: text.text().to_string(), tags: Vec::new() },
                }),
                // Drawn above, by `message_row`.
                Entry::Peer { .. } => None,
                Entry::Assistant { text, streaming } => {
                    Some(Line::Assistant { text: text.text().to_string(), streaming: *streaming })
                }
                // A sub-agent's own calls are its view's, not the conversation's.
                Entry::Tool { parent: Some(_), .. } => None,
                Entry::Tool { tool, label, state, task, .. } => {
                    Some(Line::Tool { tool: tool.clone(), label: label.clone(), state: state.with(*task) })
                }
                Entry::Note { note: NoteKind::Unknown { times }, text } => {
                    Some(Line::Note { text: crate::chat_page::unknown_line(text.text(), *times) })
                }
                Entry::Note { text, .. } => Some(Line::Note { text: text.text().to_string() }),
                Entry::AutoDenied { tool, label, .. } => {
                    Some(Line::Note { text: format!("Denied without asking: {tool} {label}") })
                }
                Entry::Notice(notice) => Some(Line::Notice { notice: notice.clone() }),
            };
            entries.extend(line);
            at += 1;
        }
        let (live, doing) = (chat.transcript.live, self.remote_doing(task));
        let (draft, held, queued) = (chat.draft.text().to_string(), chat.held, self.remote_waiting(Some(chat), task));
        Some(Conversation { task, native: true, live, doing, entries, draft, queued, held })
    }

    /// Task `task`'s messages waiting for its agent: the one `chat` holds for its start, then its queue.
    fn remote_waiting(&self, chat: Option<&super::chat::Chat>, task: TaskId) -> Vec<Waiting> {
        let held = chat.and_then(|chat| chat.queued.clone()).map(|text| Waiting { id: None, text });
        let queue = self.queue_of(&Subject::Task(task)).iter();
        // Another agent's by its row's line: never as the user's words.
        let text = |q: &crate::tasks::Queued| q.draft.map_or_else(|| q.text.clone(), |_| self.queued_line(q));
        held.into_iter().chain(queue.map(|q| Waiting { id: Some(q.id), text: text(q) })).collect()
    }

    /// Task `task`'s workspace: each pane of its space's tabs in reading order, with its own
    /// tabs. `None`: no such task.
    pub fn remote_workspace(&self, task: TaskId) -> Option<Workspace> {
        self.tasks.get(task)?;
        let space = self.task_space(task);
        let at = self.space_tabs(&space);
        let focus = |at: usize| if at == self.active { self.focused } else { self.tabs[at].focused };
        let focused = at.iter().find(|at| **at == self.active).or(at.first()).and_then(|at| focus(*at));
        let tab = |id: PaneId| {
            let pane = self.pane(id)?;
            let (task, url) = match &pane.kind {
                Kind::Conversation { subject } => (subject.task(), None),
                Kind::Web { url, .. } => (None, Some(bare_url(url))),
                _ => (None, None),
            };
            let title = match &pane.kind {
                Kind::Conversation { subject } => self.named(subject),
                _ => String::new(),
            };
            Some(TabView { id, kind: pane.kind.name(), title, task, url })
        };
        let pane = |leaf: PaneId| {
            let tabs = self.stack_shown(leaf).map_or_else(|| vec![leaf], |stack| stack.tabs.clone());
            PaneView { shown: leaf, tabs: tabs.into_iter().filter_map(tab).collect() }
        };
        let panes = at.iter().flat_map(|at| self.leaves_of(*at)).map(pane).collect();
        Some(Workspace { task, name: self.space_title(&space), focused, panes })
    }

    /// The terminals of the tasks' workspaces: what a device may watch and, with `control`, type in. Never
    /// the user's sign-in on a machine, moved there, nor a terminal on one.
    pub fn remote_terminals(&self) -> Vec<PaneId> {
        let tasks = self.task_inbox().into_iter().map(|(_, task)| task.id);
        let mut spaces: Vec<Owner> = tasks.map(|id| self.task_space(id)).collect();
        spaces.dedup();
        let at = spaces.iter().flat_map(|space| self.space_tabs(space));
        let panes = at.flat_map(|at| self.with_stacked(self.leaves_of(at)));
        let signing = self.hosts.signing.as_ref().map(|s| s.pane);
        let here = |id: PaneId| Some(id) != signing && self.shell_host(id).is_none();
        let terminal = |id: &PaneId| here(*id) && self.pane(*id).is_some_and(|pane| pane.kind == Kind::Terminal);
        let mut panes: Vec<PaneId> = panes.filter(terminal).collect();
        panes.sort_unstable();
        panes.dedup();
        panes
    }

    /// What a device can see change, by topic: `tasks`, `cards`, `status`, `prs`, `agents`, `routines`,
    /// `conversation/<task>`,
    /// `workspace/<task>`, each with a value that changes when it does. Terminals are the shell's.
    pub fn remote_digest(&self) -> Vec<(String, u64)> {
        let cards = self.remote_cards();
        let mut topics = vec![
            ("tasks".to_string(), hash(&(self.remote_tasks(), self.remote_repos()))),
            ("cards".into(), hash(&cards)),
            ("status".into(), self.remote_status_topic(cards.len())),
            ("prs".into(), hash(&self.remote_prs())),
            ("agents".into(), hash(&self.remote_agents())),
            ("routines".into(), hash(&self.remote_routines())),
        ];
        for (_, task) in self.task_inbox() {
            let chat = self.chat(&Subject::Task(task.id)).map(|chat| {
                let t = &chat.transcript;
                let composer = (chat.draft.text(), chat.held);
                (t.revision(), t.live, t.cards.len(), t.turn.as_ref().map(|turn| turn.tool.clone()), composer)
            });
            let mut hasher = DefaultHasher::new();
            chat.hash(&mut hasher);
            // Its line names the machine while that is away (`remote_doing`).
            self.away_worker(&Subject::Task(task.id)).is_some().hash(&mut hasher);
            hash(&self.remote_waiting(self.chat(&Subject::Task(task.id)), task.id)).hash(&mut hasher);
            topics.push((format!("conversation/{}", task.id), hasher.finish()));
            topics.push((format!("workspace/{}", task.id), hash(&self.remote_workspace(task.id))));
            topics.extend(self.remote_brief_topic(task.id).map(|v| (format!("brief/{}", task.id), v)));
        }
        topics
    }

    /// Whether a device's `answers` to task `task`'s card `ticket` of its agent's run `run` would be taken.
    pub fn remote_answer_check(
        &self,
        task: TaskId,
        ticket: u64,
        run: u64,
        answers: &[Vec<usize>],
    ) -> Result<(), Refused> {
        self.tasks.there(task).ok_or(Refused::NotFound)?;
        // A member's goes with its task, done while its agent stops.
        if self.tasks.host(task) != task && !self.tasks.open(task) {
            return Err(Refused::Stale);
        }
        let chat = self.chat(&Subject::Task(task)).ok_or(Refused::Stale)?;
        let waits = chat.transcript.live && chat.run == run && chat.front_is(ticket) && !chat.deny;
        let form = chat.form().filter(|_| waits).ok_or(Refused::Stale)?;
        if form.panes.is_empty() && form.fits(answers) { Ok(()) } else { Err(Refused::Invalid) }
    }

    /// Whether a device's message `text` to task `task`'s agent would be taken: sent, or queued
    /// for its turn or its start.
    pub fn remote_message_check(&self, task: TaskId, text: &str, grants: Grants) -> Result<(), Refused> {
        if matches!(self.tasks.live(task).ok_or(Refused::NotFound)?.state, State::Done | State::Cleaned) {
            return Err(Refused::Done);
        }
        if text.trim().is_empty() {
            return Err(Refused::Empty);
        }
        let subject = Subject::Task(task);
        if self.talk_view(&subject) != transcript::View::Native {
            return Err(Refused::Terminal);
        }
        if self.is_ending(&subject) {
            return Err(Refused::Stopping);
        }
        if !self.talk_live(&subject) && self.agent_start(&subject).is_none() {
            return Err(Refused::NoAgent);
        }
        if self.worktree_stuck(task) {
            return Err(Refused::NoWorktree);
        }
        if !grants.control && self.remote_unasked(task) {
            return Err(Refused::Unasked);
        }
        if !self.queue_room(&subject, text) {
            return Err(Refused::Full);
        }
        Ok(())
    }

    /// Whether a device's stop of task `task`'s turn would be taken: one runs, in a native
    /// conversation whose agent is not stopping already.
    pub fn remote_stop_check(&self, task: TaskId) -> Result<(), Refused> {
        self.tasks.live(task).ok_or(Refused::NotFound)?;
        let subject = Subject::Task(task);
        if self.talk_view(&subject) != transcript::View::Native {
            return Err(Refused::Terminal);
        }
        if self.is_ending(&subject) {
            return Err(Refused::Stopping);
        }
        let runs = self.chat(&subject).is_some_and(|chat| chat.transcript.turn.is_some());
        if runs { Ok(()) } else { Err(Refused::Idle) }
    }

    /// Whether a device's send-now of task `task`'s queue would be taken: as its Send now
    /// (`queue_sends`), and to an agent that asks nothing only with `control`.
    pub fn remote_send_now_check(&self, task: TaskId, grants: Grants) -> Result<(), Refused> {
        self.tasks.live(task).ok_or(Refused::NotFound)?;
        let subject = Subject::Task(task);
        if self.talk_view(&subject) != transcript::View::Native {
            return Err(Refused::Terminal);
        }
        if !self.queue_sends(&subject) {
            return Err(Refused::Unqueued);
        }
        if !grants.control && self.remote_unasked(task) {
            return Err(Refused::Unasked);
        }
        Ok(())
    }

    /// Whether a device's snooze of task `task` would be taken: an open task.
    pub fn remote_snooze_check(&self, task: TaskId) -> Result<(), Refused> {
        let task = self.tasks.live(task).ok_or(Refused::NotFound)?;
        if task.later.as_ref().is_some_and(|later| later.then == crate::later::Then::Start) {
            return Err(Refused::Timed);
        }
        if task.undone() { Ok(()) } else { Err(Refused::Done) }
    }

    /// Task `task`'s agent asks nothing: it runs in `bypassPermissions`, or would start so.
    pub(super) fn remote_unasked(&self, task: TaskId) -> bool {
        let subject = Subject::Task(task);
        let chat = self.chat(&subject);
        let mode = chat.and_then(|chat| chat.transcript.mode.as_deref());
        match self.talk_live(&subject) {
            // Started so, or switched to it since (Claude's mode, as it reports it).
            true => chat.is_some_and(|chat| chat.unasked) || mode == Some(crate::routines::BYPASS),
            false => self.starts_unasked(&subject),
        }
    }

    fn starts_unasked(&self, subject: &Subject) -> bool {
        matches!(self.agent_would(subject), Some((crate::agents::Start::New(launch), _)) if launch.bypass)
    }

    /// Task `task`'s agent started (or its session gone on with) if it does not run, as the
    /// user's ↵ starts it, with the view left alone: no space opened, no drawer, no worktree but the
    /// one chosen for it (`chosen_worktree`).
    /// One that would ask nothing starts only for a device with `control`.
    fn remote_start(&mut self, task: TaskId, grants: Grants, effects: &mut Vec<Effect>) {
        let subject = Subject::Task(task);
        if self.talk_live(&subject) || self.is_ending(&subject) {
            return;
        }
        self.read_before_resume(&subject, false, effects);
        if self.talk_live(&subject) {
            return;
        }
        if !grants.control && self.starts_unasked(&subject) {
            return;
        }
        if self.chosen_worktree(task, effects) {
            return;
        }
        let brief = self.tasks.get(task).and_then(|task| task.materials_dir().map(str::to_string));
        if let Some(start) = self.agent_start(&subject) {
            self.launch(subject, start, brief, effects);
        }
    }

    /// Whether a device may type into `pane`: a terminal of a task's workspace.
    pub fn remote_input_check(&self, pane: PaneId) -> Result<(), Refused> {
        if self.remote_terminals().contains(&pane) { Ok(()) } else { Err(Refused::NotFound) }
    }

    pub(super) fn remote_act(&mut self, action: Action, grants: Grants, effects: &mut Vec<Effect>) {
        match action {
            Action::RemoteAnswer { task, ticket, run, answers } => {
                if self.remote_answer_check(task, ticket, run, &answers).is_err() {
                    return;
                }
                let (subject, now) = (Subject::Task(task), self.now);
                let Some(chat) = self.chat_mut(&subject) else { return };
                let Some((_, answers)) = chat.transcript.reply_with(&answers, now) else { return };
                effects.push(Effect::AgentAnswers { task: subject.clone(), ticket, answers });
                self.end_snooze(&subject);
                self.chat_state(&subject);
            }
            Action::RemoteInput { pane, text } => {
                if self.remote_input_check(pane).is_ok() && !text.is_empty() {
                    effects.push(Effect::RemoteInput { pane, text });
                }
            }
            Action::RemoteMessage { task, text } => {
                if self.remote_message_check(task, &text, grants).is_err() {
                    return;
                }
                let subject = Subject::Task(task);
                let before: Vec<u64> = self.queue_of(&subject).iter().map(|queued| queued.id).collect();
                // A device's never waits for room: what waits goes before it, unless it may not start its agent.
                if grants.control || self.talk_live(&subject) || !self.starts_unasked(&subject) {
                    self.unline(&subject);
                }
                self.send_or_queue(&subject, text.clone(), effects);
                // Queued without `control`: marked, so it is not sent once its agent asks nothing.
                if !grants.control
                    && let Some(queue) = self.queue_mut(&subject)
                {
                    queue
                        .iter_mut()
                        .filter(|queued| !before.contains(&queued.id))
                        .for_each(|queued| queued.device = true);
                }
                if !grants.control {
                    self.device_sent(&subject, &text);
                }
                self.remote_start(task, grants, effects);
            }
            Action::RemoteStop { task } => {
                if self.remote_stop_check(task).is_err() {
                    return;
                }
                let subject = Subject::Task(task);
                if let Some(chat) = self.chat_mut(&subject) {
                    chat.held = true;
                }
                effects.push(Effect::AgentInterrupt { task: subject });
            }
            Action::RemoteSendNow { task } => {
                if self.remote_send_now_check(task, grants).is_ok() {
                    self.queue_send_all(&Subject::Task(task), !grants.control, effects);
                }
            }
            Action::RemoteSnooze { task, until } => {
                if self.remote_snooze_check(task).is_ok() {
                    self.tasks.snooze_unsaid(task, until);
                }
            }
            Action::RemoteTask { line, known } => {
                if let Some(id) = self.file_titled(&line, Some(known), None, true) {
                    self.remote_start(id, grants, effects);
                }
            }
            Action::RemoteCity { task } => self.remote_city_follow(task),
            Action::RemoteRoutines => self.remote_routines_at = Some(self.now),
            _ => {}
        }
    }
}

/// The first message as its parts: its words, the tags taken out (`>app fix it` is `fix it`, `>app`).
fn user_line(parts: &[compose::Part]) -> Line {
    let (mut text, mut tags) = (String::new(), Vec::new());
    for part in parts {
        match part {
            compose::Part::Text(words) if text.ends_with(' ') => text.push_str(words.trim_start_matches(' ')),
            compose::Part::Text(words) => text.push_str(words),
            compose::Part::Tag { word, .. } => tags.push(word.clone()),
        }
    }
    // Only what a tag left: the first line's indentation stays (`#web\n    echo` is `    echo`).
    let text = text.trim_start_matches(' ').trim_start_matches(['\n', '\r']).trim_end();
    Line::User { text: text.to_string(), tags }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::ask::{Chosen, Form};
    use crate::transcript::Event;

    /// A phone says what the desktop's row does, never a bare kind that reads as the agent's words.
    #[test]
    fn unknown_output_says_so_with_its_count() {
        let mut m = asking();
        for _ in 0..2 {
            m.chats[0].transcript.fold(Event::Unknown { kind: "made_up_kind".into() }, 2);
        }
        let talk = m.remote_conversation(1).unwrap();
        let Some(Line::Note { text }) = talk.entries.last() else { panic!("{:?}", talk.entries) };
        assert_eq!(text, "(unknown output) made_up_kind × 2");
    }

    #[test]
    fn a_tools_rows_calls_are_read_by_its_group() {
        let mut m = asking();
        let start = |id: &str, label: &str| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: "Bash".into(),
            station: crate::activity::Station::Shell,
            label: label.into(),
            detail: transcript::Text::default(),
            diff: None,
            // A command's: its output is kept.
            gist: crate::gist::claude("Bash", &serde_json::json!({ "command": label })),
        };
        let long = "x".repeat(MAX_CALL_OUTPUT + 5);
        let end = |id: &str, failed, output: &str| Event::ToolEnd {
            id: id.into(),
            failed,
            output: Some(transcript::Text::new(output)),
        };
        let secret = "made-up\nDB_PASSWORD=made-up-private-value";
        for event in [start("a", "ls"), end("a", false, secret), start("b", "cargo test"), end("b", true, &long)] {
            m.chats[0].transcript.fold(event, 2);
        }
        let talk = m.remote_conversation(1).unwrap();
        let Some(Line::Tools { group, calls: 2, failed: 1, .. }) = talk.entries.last() else {
            panic!("{:?}", talk.entries)
        };
        let whole = m.remote_tool_calls(1, *group).expect("the group");
        assert_eq!(whole.calls[1].output.as_ref().map(String::len), Some(MAX_CALL_OUTPUT + 5), "whole until cut");
        let mut read = whole;
        read.cut();
        let labels: Vec<&str> = read.calls.iter().map(|call| call.label.as_str()).collect();
        assert_eq!(labels, ["ls", "cargo test"]);
        // As the drawer shows it: a credential-shaped line's value is hidden.
        let first = read.calls[0].output.as_deref().unwrap();
        assert!(first.starts_with("made-up\n") && !first.contains("made-up-private-value"), "{first}");
        assert!(!read.calls[0].output_cut);
        let cut = &read.calls[1];
        assert_eq!(
            (cut.state, cut.output.as_ref().map(String::len), cut.output_cut),
            (Call::Failed, Some(MAX_CALL_OUTPUT), true)
        );
        // No group starts there, or no such task.
        assert_eq!(m.remote_tool_calls(1, group + 1000), None);
        assert_eq!(m.remote_tool_calls(2, *group), None);
        let json = serde_json::to_value(&read).unwrap();
        assert_eq!((&json["calls"][1]["state"], &json["calls"][0]["sub"]), (&"failed".into(), &false.into()));
    }

    const ALL: Grants = Grants { read: true, answer: true, start: true, control: true };
    const READ: Grants = Grants { read: true, answer: false, start: false, control: false };

    /// A model with task 1, its native agent asking a card of one single-select question (3
    /// options) and one multi-select (2), ticket 7.
    pub(in crate::model) fn asking() -> Model {
        let mut m = Model::default();
        // Not of stay awake: its hold on a working agent would join the effects.
        m.awake.mode = crate::awake::Mode::Off;
        let id = m.tasks.add("Rebase it".into(), 1, State::Running);
        assert_eq!(id, 1);
        let subject = Subject::Task(id);
        let mut chat = super::super::chat::Chat::new(subject.clone());
        chat.transcript.live = true;
        let q = |options: usize, multi| crate::ask::Question {
            header: transcript::Text::new("H"),
            question: transcript::Text::new("Which?"),
            options: (0..options)
                .map(|i| crate::ask::Choice {
                    label: transcript::Text::new(&format!("o{i}")),
                    description: transcript::Text::default(),
                })
                .collect(),
            multi,
        };
        let form = Form::new(vec![q(3, false), q(2, true)]);
        chat.transcript.fold(Event::Text { text: transcript::Text::new("Shall I?") }, 1);
        chat.transcript.cards.push_back(transcript::Card {
            ticket: 7,
            tool: "AskUserQuestion".into(),
            label: String::new(),
            detail: transcript::Text::default(),
            len: 0,
            cut: false,
            claim: transcript::Text::default(),
            expanded: false,
            ask: form,
            asked: None,
        });
        m.chats.push(chat);
        m
    }

    fn answer(answers: Vec<Vec<usize>>) -> Action {
        Action::RemoteAnswer { task: 1, ticket: 7, run: 0, answers }
    }

    #[test]
    fn a_device_sends_only_what_its_grants_name() {
        let input = Action::RemoteInput { pane: 1, text: "ls\r".into() };
        assert_eq!(refusal(&answer(vec![]), Origin::Remote(ALL)), None);
        assert_eq!(refusal(&input, Origin::Remote(ALL)), None);
        assert_eq!(refusal(&answer(vec![]), Origin::Remote(READ)), Some(REFUSED));
        assert_eq!(refusal(&input, Origin::Remote(Grants { control: false, ..ALL })), Some(REFUSED));
        let said = Action::RemoteMessage { task: 1, text: "go".into() };
        let new = Action::RemoteTask { line: "fix it".into(), known: Default::default() };
        assert_eq!(refusal(&said, Origin::Remote(ALL)), None);
        assert_eq!(refusal(&new, Origin::Remote(ALL)), None);
        assert_eq!(refusal(&said, Origin::Remote(READ)), Some(REFUSED));
        assert_eq!(refusal(&new, Origin::Remote(Grants { start: false, ..ALL })), Some(REFUSED));
        // Nothing else, whatever its grants: not a split, not the user's own answer.
        assert_eq!(refusal(&Action::FocusEditOpen, Origin::Remote(ALL)), Some(REFUSED));
        assert_eq!(
            refusal(
                &Action::TalkAsk { card: Model::default().card_id(&Subject::Task(1), 7), act: crate::ask::Act::Submit },
                Origin::Remote(ALL)
            ),
            Some(REFUSED)
        );
        // A remote action is a device's alone.
        for origin in [Origin::User, Origin::Socket, Origin::System] {
            assert_eq!(refusal(&answer(vec![]), origin), Some(REMOTES_ALONE));
            assert_eq!(refusal(&input, origin), Some(REMOTES_ALONE));
            assert_eq!(refusal(&said, origin), Some(REMOTES_ALONE));
            assert_eq!(refusal(&new, origin), Some(REMOTES_ALONE));
        }
    }

    /// Each of a task's times, and when it wakes only while it sleeps.
    #[test]
    fn a_task_row_gives_its_times() {
        let mut m = asking();
        let task = m.tasks.list.iter_mut().find(|t| t.id == 1).unwrap();
        (task.created, task.started_at, task.finished_at, task.asleep) = (Some(1), Some(2), Some(3), Some(4));
        let row = &m.remote_tasks()[0];
        assert_eq!((row.filed, row.started, row.finished), (Some(1), Some(2), Some(3)));
        assert_eq!((row.group, row.wakes), (Group::Sleeping, Some(4)));
        // Another group's has no such time, though one was kept.
        m.tasks.list.iter_mut().find(|t| t.id == 1).unwrap().state = State::Done;
        let row = &m.remote_tasks()[0];
        assert_eq!((row.group, row.wakes), (Group::Done, None));
    }

    #[test]
    fn a_device_reads_the_task_its_card_and_its_conversation() {
        let m = asking();
        let tasks = m.remote_tasks();
        assert_eq!(tasks.len(), 1);
        assert_eq!((tasks[0].id, tasks[0].card, tasks[0].title.as_str()), (1, Some(7), "Rebase it"));
        let cards = m.remote_cards();
        assert_eq!(cards.len(), 1);
        assert_eq!((cards[0].task, cards[0].ticket, cards[0].questions.len()), (1, 7, 2));
        assert_eq!(cards[0].questions[0].options[2].label, "o2");
        assert!(cards[0].questions[1].multi);
        let talk = m.remote_conversation(1).expect("task 1");
        assert!(talk.native && talk.live);
        assert_eq!(talk.entries, vec![Line::Assistant { text: "Shall I?".into(), streaming: false }]);
        assert_eq!(m.remote_conversation(2), None);
        let json = serde_json::to_value(&talk.entries).unwrap();
        assert_eq!(json[0]["kind"], "assistant");
    }

    #[test]
    fn the_first_message_comes_without_its_tags_and_with_them_apart() {
        // A task filed as `>app fix the login`: its first message is asked as the Mac draws it.
        let mut m = Model::default();
        let id = m.tasks.add("fix the login".into(), 1, State::Running);
        let mut chat = super::super::chat::Chat::new(Subject::Task(id));
        chat.transcript.send(">app fix the login", 1);
        chat.transcript.send("and >web too", 2);
        let first = chat.transcript.items().next().map(|item| item.id).unwrap();
        let tag = |word: &str| compose::Part::Tag { mark: '>', word: word.into() };
        chat.asked = Some((first, vec![tag(">app"), compose::Part::Text(" fix the login".into())]));
        m.chats.push(chat);
        let entries = m.remote_conversation(id).unwrap().entries;
        let user = |text: &str, tags: &[&str]| Line::User {
            text: text.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        };
        // A later message is as written: only the first was filed from a line.
        assert_eq!(entries, [user("fix the login", &[">app"]), user("and >web too", &[])]);
        let json = serde_json::to_value(&entries).unwrap();
        assert!(json[1].get("tags").is_none(), "{json}");
        // A tag between words leaves one space; a tag's own line leaves the next one's indentation.
        let mid = [compose::Part::Text("fix ".into()), tag(">app"), compose::Part::Text(" now".into())];
        assert_eq!(user_line(&mid), user("fix now", &[">app"]));
        let own = [tag(">app"), compose::Part::Text("\n    echo one\n    echo two".into())];
        assert_eq!(user_line(&own), user("    echo one\n    echo two", &[">app"]));
        // A `>word` its task kept as text stays in the text: only the repository it took is a tag.
        let task: crate::tasks::Task = serde_json::from_value(serde_json::json!({
            "id": 1, "title": "explain echo hello >out", "repo": "/code/app", "state": "captured", "filed": 1
        }))
        .unwrap();
        let parts = compose::parts(">app explain echo hello >out", &task);
        assert_eq!(user_line(&parts), user("explain echo hello >out", &[">app"]));
    }

    #[test]
    fn a_device_answers_a_card_once_with_answers_that_fit() {
        let mut m = asking();
        // Too few answers, an option out of range, two picks on a single-select question: refused.
        for bad in [vec![vec![0]], vec![vec![3], vec![0]], vec![vec![0, 1], vec![0]], vec![vec![0], vec![]]] {
            assert_eq!(m.remote_answer_check(1, 7, 0, &bad), Err(Refused::Invalid));
            assert_eq!(m.update(answer(bad).sent_by(Origin::Remote(ALL))), vec![]);
        }
        assert_eq!(m.remote_answer_check(1, 6, 0, &[vec![0], vec![1]]), Err(Refused::Stale));
        assert_eq!(m.remote_answer_check(9, 7, 0, &[vec![0], vec![1]]), Err(Refused::NotFound));
        // Without `answer`: nothing.
        assert_eq!(m.update(answer(vec![vec![2], vec![0, 1]]).sent_by(Origin::Remote(READ))), vec![]);
        let effects = m.update(answer(vec![vec![2], vec![0, 1]]).sent_by(Origin::Remote(ALL)));
        let chosen = vec![Chosen { options: vec![2], other: None }, Chosen { options: vec![0, 1], other: None }];
        assert_eq!(effects, vec![Effect::AgentAnswers { task: Subject::Task(1), ticket: 7, answers: chosen }]);
        assert!(m.remote_cards().is_empty());
        // Again: the card is gone.
        assert_eq!(m.remote_answer_check(1, 7, 0, &[vec![2], vec![0, 1]]), Err(Refused::Stale));
        assert_eq!(m.update(answer(vec![vec![2], vec![0, 1]]).sent_by(Origin::Remote(ALL))), vec![]);
    }

    #[test]
    fn the_digest_moves_when_a_card_is_answered() {
        let mut m = asking();
        let before = m.remote_digest();
        assert_eq!(
            before.iter().map(|(topic, _)| topic.as_str()).collect::<Vec<_>>(),
            ["tasks", "cards", "status", "prs", "agents", "routines", "conversation/1", "workspace/1", "brief/1"]
        );
        assert_eq!(m.remote_digest(), before);
        m.update(answer(vec![vec![0], vec![1]]).sent_by(Origin::Remote(ALL)));
        let after = m.remote_digest();
        let moved: Vec<&str> = before.iter().zip(&after).filter(|(a, b)| a != b).map(|(a, _)| a.0.as_str()).collect();
        assert_eq!(moved, ["tasks", "cards", "status", "agents", "conversation/1", "brief/1"]);
    }

    #[test]
    fn a_device_types_only_into_a_terminal_of_a_tasks_workspace() {
        let mut m = asking();
        // Task 1's workspace, with a terminal; a terminal on Home is none of a task's.
        assert_eq!(m.remote_terminals(), Vec::<PaneId>::new());
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User));
        assert_eq!(m.remote_terminals(), Vec::<PaneId>::new(), "a terminal on Home");
        m.update(Action::TaskGo { id: Some(1) }.sent_by(Origin::User));
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User));
        let workspace = m.remote_workspace(1).expect("task 1");
        let terminals = m.remote_terminals();
        let kinds: Vec<&str> = workspace.panes.iter().flat_map(|p| p.tabs.iter().map(|t| t.kind)).collect();
        assert_eq!(terminals.len(), 1);
        assert_eq!(kinds.iter().filter(|k| **k == "terminal").count(), 1, "{workspace:?}");
        assert_eq!(workspace.focused, Some(terminals[0]));
        for &pane in &terminals {
            let input = Action::RemoteInput { pane, text: "ls\r".into() };
            assert_eq!(m.update(input.clone().sent_by(Origin::Remote(READ))), vec![]);
            assert_eq!(
                m.update(input.sent_by(Origin::Remote(ALL))),
                vec![Effect::RemoteInput { pane, text: "ls\r".into() }]
            );
        }
        // A sign-in the user moved there is theirs alone.
        let host = crate::hosts::HostId { provider: "lab".into(), id: "up".into() };
        let (pane, login) = (terminals[0], crate::hosts::Login::GitHub);
        m.hosts.signing = Some(crate::hosts::Signing { pane, host, login, code: None, failed: false });
        assert_eq!(m.remote_terminals(), Vec::<PaneId>::new());
        m.hosts.signing = None;
        let stray = Action::RemoteInput { pane: 999, text: "ls\r".into() };
        assert_eq!(m.update(stray.sent_by(Origin::Remote(ALL))), vec![]);
    }

    /// The start effect, if any, and the task it starts.
    fn starts(effects: &[Effect]) -> Vec<Subject> {
        effects
            .iter()
            .filter_map(|e| if let Effect::StartAgent { task, .. } = e { Some(task.clone()) } else { None })
            .collect()
    }

    fn message(task: TaskId, text: &str) -> Action {
        Action::RemoteMessage { task, text: text.into() }
    }

    #[test]
    fn a_devices_message_starts_an_idle_agent_and_waits_for_it_the_view_left_alone() {
        let mut m = Model::default();
        // Not of stay awake: its hold on a working agent would join the effects.
        m.awake.mode = crate::awake::Mode::Off;
        m.update(Action::TaskAdd {
            title: "Rebase it".into(),
            priority: 3,
            state: State::Triaged,
            tab: None,
            assign: Default::default(),
        });
        let (space, tabs) = (m.space().clone(), m.tabs.len());
        assert_eq!(m.remote_message_check(1, "  ", ALL), Err(Refused::Empty));
        assert_eq!(m.remote_message_check(9, "go", ALL), Err(Refused::NotFound));
        // Without `answer`: nothing.
        assert_eq!(m.update(message(1, "and test it").sent_by(Origin::Remote(READ))), vec![]);
        let effects = m.update(message(1, "and test it").sent_by(Origin::Remote(ALL)));
        assert_eq!(starts(&effects), [Subject::Task(1)], "{effects:?}");
        // No drawer, no space, no tab: the user's view stays.
        assert_eq!((m.talk.is_none(), m.space(), m.tabs.len()), (true, &space, tabs));
        let view = m.remote_conversation(1).unwrap();
        assert_eq!(view.queued.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["and test it"]);
        assert!(view.queued[0].id.is_some() && !view.held, "in the task's queue, not the Mac's composer");
        // Started: the task is asked first; its turn ends, then the message that waited goes.
        let subject = Subject::Task(1);
        let effects =
            m.update(Action::AgentStarted { task: subject.clone(), session: None, at: 1 }.sent_by(Origin::System));
        assert_eq!(effects, vec![], "the task's own turn first");
        let finished = Event::TurnFinished { outcome: crate::transcript::Outcome::Completed };
        let effects = m.update(
            Action::AgentEvents { task: subject.clone(), events: vec![finished], at: 2 }.sent_by(Origin::System),
        );
        assert!(effects.contains(&Effect::AgentSend { task: subject, text: "and test it".into() }), "{effects:?}");
        assert!(m.remote_conversation(1).unwrap().queued.is_empty());
        assert!(m.chat(&Subject::Task(1)).is_some_and(|chat| chat.draft.text().is_empty()));
    }

    #[test]
    fn a_device_does_not_message_an_agent_that_is_stopping() {
        let mut m = Model::default();
        m.update(Action::TaskAdd {
            title: "Rebase it".into(),
            priority: 3,
            state: State::Triaged,
            tab: None,
            assign: Default::default(),
        });
        crate::model::tests::started(&mut m, Action::TaskTalk { id: 1 });
        let subject = Subject::Task(1);
        m.update(Action::AgentStarted { task: subject.clone(), session: None, at: 1 }.sent_by(Origin::System));
        m.ending.push(subject);
        assert_eq!(m.remote_message_check(1, "go", ALL), Err(Refused::Stopping));
        assert_eq!(m.update(message(1, "go").sent_by(Origin::Remote(ALL))), vec![]);
        assert!(m.remote_conversation(1).unwrap().queued.is_empty());
    }

    #[test]
    fn a_devices_message_goes_now_to_an_idle_agent_and_is_queued_while_a_turn_runs() {
        let mut m = Model::default();
        m.update(Action::TaskAdd {
            title: "Rebase it".into(),
            priority: 3,
            state: State::Triaged,
            tab: None,
            assign: Default::default(),
        });
        crate::model::tests::started(&mut m, Action::TaskTalk { id: 1 });
        let subject = Subject::Task(1);
        m.update(Action::AgentStarted { task: subject.clone(), session: None, at: 1 }.sent_by(Origin::System));
        let turn = |m: &mut Model, event: Event| {
            m.update(Action::AgentEvents { task: subject.clone(), events: vec![event], at: 2 }.sent_by(Origin::System))
        };
        turn(&mut m, Event::TurnFinished { outcome: crate::transcript::Outcome::Completed });
        let idle = m.update(message(1, "now").sent_by(Origin::Remote(ALL)));
        assert_eq!(idle, vec![Effect::AgentSend { task: subject.clone(), text: "now".into() }]);
        turn(&mut m, Event::TurnStarted);
        let before = m.remote_digest();
        assert_eq!(m.update(message(1, "later").sent_by(Origin::Remote(ALL))), vec![], "queued, not sent");
        let view = m.remote_conversation(1).unwrap();
        assert_eq!(view.queued.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["later"]);
        assert!(view.queued[0].id.is_some() && !view.held);
        let moved: Vec<String> =
            before.iter().zip(m.remote_digest()).filter(|(a, b)| **a != *b).map(|(a, _)| a.0.clone()).collect();
        assert!(moved.contains(&"conversation/1".to_string()), "{moved:?}");
        // The turn ends: the queued message goes.
        let effects = turn(&mut m, Event::TurnFinished { outcome: crate::transcript::Outcome::Completed });
        assert!(effects.contains(&Effect::AgentSend { task: subject, text: "later".into() }), "{effects:?}");
        // The composer's text on the Mac is the device's to see.
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Replace { range: None, text: "half a tho".into() } });
        assert_eq!(m.remote_conversation(1).unwrap().draft, "half a tho");
    }

    #[test]
    fn a_device_stops_a_turn_sends_the_queue_now_and_snoozes_a_task() {
        let mut m = Model::default();
        m.update(Action::TaskAdd {
            title: "Rebase it".into(),
            priority: 3,
            state: State::Triaged,
            tab: None,
            assign: Default::default(),
        });
        crate::model::tests::started(&mut m, Action::TaskTalk { id: 1 });
        let subject = Subject::Task(1);
        m.update(Action::AgentStarted { task: subject.clone(), session: None, at: 1 }.sent_by(Origin::System));
        let turn = |m: &mut Model, event: Event| {
            m.update(Action::AgentEvents { task: subject.clone(), events: vec![event], at: 2 }.sent_by(Origin::System))
        };
        let device = Origin::Remote(Grants { control: false, ..ALL });
        let (stop, send) = (Action::RemoteStop { task: 1 }, Action::RemoteSendNow { task: 1 });
        // Idle, with no queue: nothing to stop, nothing to send.
        turn(&mut m, Event::TurnFinished { outcome: crate::transcript::Outcome::Completed });
        assert_eq!(m.remote_stop_check(1), Err(Refused::Idle));
        assert_eq!(m.remote_send_now_check(1, ALL), Err(Refused::Unqueued));
        assert_eq!(m.update(stop.clone().sent_by(device)), vec![]);
        assert_eq!(m.update(send.clone().sent_by(device)), vec![]);
        assert_eq!(m.remote_stop_check(9), Err(Refused::NotFound));
        // A turn runs, a message queued: send now puts it into the turn, or stops the turn for it.
        turn(&mut m, Event::TurnStarted);
        m.update(message(1, "later").sent_by(device));
        assert_eq!(m.remote_send_now_check(1, ALL), Ok(()));
        let effects = m.update(send.sent_by(device));
        let sent = Effect::AgentSend { task: subject.clone(), text: "later".into() };
        let stopped = Effect::AgentInterrupt { task: subject.clone() };
        assert!(effects == vec![sent] || effects == vec![stopped.clone()], "{effects:?}");
        // Stop: the turn interrupted, its queue held.
        assert_eq!(m.remote_stop_check(1), Ok(()));
        assert_eq!(m.update(stop.clone().sent_by(device)), vec![stopped]);
        assert!(m.remote_conversation(1).unwrap().held);
        // Only with `answer`; nobody else's.
        assert_eq!(refusal(&stop, Origin::Remote(READ)), Some(REFUSED));
        assert_eq!(refusal(&stop, Origin::Socket), Some(REMOTES_ALONE));
        // Snoozed until then; a done task is not.
        let snooze = Action::RemoteSnooze { task: 1, until: 5_000 };
        assert_eq!(refusal(&snooze, Origin::Remote(READ)), Some(REFUSED));
        // The user's Undo stays theirs: it takes back their hold, not the device's snooze.
        m.update(Action::TaskAdd {
            title: "Other".into(),
            priority: 3,
            state: State::Triaged,
            tab: None,
            assign: Default::default(),
        });
        m.update(Action::TaskHold { id: 2 });
        m.update(snooze.sent_by(device));
        assert_eq!(m.tasks.get(1).and_then(|task| task.snoozed_until()), Some(5_000));
        m.update(Action::TaskUndo);
        assert_eq!(m.tasks.get(2).map(|task| task.state), Some(State::Triaged), "the hold taken back");
        assert_eq!(m.tasks.get(1).and_then(|task| task.snoozed_until()), Some(5_000));
        for state in [State::Done, State::Cleaned] {
            m.tasks.list[0].state = state;
            assert_eq!(m.remote_snooze_check(1), Err(Refused::Done));
        }
        assert_eq!(m.remote_snooze_check(9), Err(Refused::NotFound));
        // A task filed to start at a time: the user's alone to change.
        m.tasks.list[0].state = State::Captured;
        m.tasks.list[0].later = Some(crate::later::Later::start_at(9_000, None));
        assert_eq!(m.remote_snooze_check(1), Err(Refused::Timed));
    }

    #[test]
    fn a_device_does_not_message_a_conversation_in_a_terminal() {
        let mut m = Model { conversation_view: transcript::View::Terminal, ..Model::default() };
        m.update(Action::TaskAdd {
            title: "Rebase it".into(),
            priority: 3,
            state: State::Triaged,
            tab: None,
            assign: Default::default(),
        });
        assert_eq!(m.remote_message_check(1, "go", ALL), Err(Refused::Terminal));
        assert_eq!(m.update(message(1, "go").sent_by(Origin::Remote(ALL))), vec![]);
    }

    #[test]
    fn a_device_starts_a_task_as_the_box_files_it_the_view_left_alone() {
        let mut m = Model::default();
        let (space, tabs) = (m.space().clone(), m.tabs.len());
        let task = |line: &str| Action::RemoteTask { line: line.into(), known: Default::default() };
        // Without `start`, or with no title: nothing.
        assert_eq!(m.update(task("fix it").sent_by(Origin::Remote(Grants { start: false, ..ALL }))), vec![]);
        assert_eq!(m.update(task("   ").sent_by(Origin::Remote(ALL))), vec![]);
        assert!(m.tasks.list.is_empty());
        // A spoken line too long for a title: cut, and asked whole, as the box's own.
        let long = "word ".repeat(150);
        let effects = m.update(task(&format!("{long} #web")).sent_by(Origin::Remote(ALL)));
        let filed = &m.tasks.list[0];
        assert_eq!((filed.title.chars().count(), filed.project.as_deref()), (crate::tasks::MAX_TITLE, Some("web")));
        assert!(filed.body.as_deref().is_some_and(|body| body.starts_with("word word")), "{:?}", filed.body);
        assert_eq!(starts(&effects), [Subject::Task(filed.id)]);
        assert_eq!((m.talk.is_none(), m.space(), m.tabs.len()), (true, &space, tabs));
    }

    fn task(m: &mut Model) {
        let assign = Default::default();
        m.update(Action::TaskAdd { title: "Rebase it".into(), priority: 3, state: State::Triaged, tab: None, assign });
    }

    fn asks(m: &mut Model, ticket: u64) {
        let ask = Event::Permission {
            ticket,
            tool: "AskUserQuestion".into(),
            label: String::new(),
            detail: transcript::Text::default(),
            len: 0,
            cut: false,
            claim: transcript::Text::default(),
            questions: vec![crate::ask::tests::question(2, false)],
        };
        let events = vec![Event::TurnStarted, ask];
        m.update(Action::AgentEvents { task: Subject::Task(1), events, at: 2 }.sent_by(Origin::System));
    }

    #[test]
    fn an_answer_names_the_run_of_the_agent_that_asked() {
        let mut m = Model::default();
        task(&mut m);
        let subject = Subject::Task(1);
        crate::model::tests::started(&mut m, Action::TaskTalk { id: 1 });
        m.update(Action::AgentStarted { task: subject.clone(), session: None, at: 1 }.sent_by(Origin::System));
        asks(&mut m, 1);
        let first = m.remote_cards()[0].clone();
        assert_eq!(first.ticket, 1);
        // The agent restarts and its new process asks again, its tickets counted from the start.
        m.update(Action::AgentExited { task: subject.clone() }.sent_by(Origin::System));
        m.update(message(1, "go on").sent_by(Origin::Remote(ALL)));
        m.update(Action::AgentStarted { task: subject, session: None, at: 3 }.sent_by(Origin::System));
        asks(&mut m, 1);
        let second = m.remote_cards()[0].clone();
        assert_eq!(second.ticket, first.ticket);
        assert_ne!(second.run, first.run);
        // The answer read for the first is stale, though its ticket and picks fit the second.
        let late = Action::RemoteAnswer { task: 1, ticket: 1, run: first.run, answers: vec![vec![0]] };
        assert_eq!(m.remote_answer_check(1, 1, first.run, &[vec![0]]), Err(Refused::Stale));
        assert_eq!(m.update(late.sent_by(Origin::Remote(ALL))), vec![]);
        assert_eq!(m.remote_answer_check(1, 1, second.run, &[vec![0]]), Ok(()));
        assert_eq!(serde_json::to_value(&second).unwrap()["run"], second.run);
    }

    #[test]
    fn a_task_whose_agent_has_not_run_is_native_by_its_view() {
        let mut m = Model::default();
        task(&mut m);
        assert!(m.chat(&Subject::Task(1)).is_none());
        let view = m.remote_conversation(1).unwrap();
        assert!(view.native && !view.live, "as `message` takes it");
        assert_eq!(m.remote_message_check(1, "go", ALL), Ok(()));
        let mut m = Model { conversation_view: transcript::View::Terminal, ..Model::default() };
        task(&mut m);
        assert!(!m.remote_conversation(1).unwrap().native);
    }

    /// The start effect's `bypass`, if one starts.
    fn bypass(effects: &[Effect]) -> Option<bool> {
        effects.iter().find_map(|e| match e {
            Effect::StartAgent { start: crate::agents::Start::New(launch), .. } => Some(launch.bypass),
            _ => None,
        })
    }

    #[test]
    fn only_a_device_with_control_tells_or_starts_an_armed_routines_run_that_asks_nothing() {
        use crate::routines::{BYPASS, Routine, Trigger};
        let mut m = Model::default();
        let ci = Routine {
            name: "ci".into(),
            file: "ci.md".into(),
            repo: None,
            own: false,
            trigger: Trigger::Cron { pattern: "0 7 * * *".into() },
            last_due: None,
            next_fire: Some(9),
            model: None,
            pick: Default::default(),
            agent: None,
            effort: None,
            permission: Some(BYPASS.into()),
            body: "Made up.".into(),
            hash: "h1".into(),
        };
        let set = Action::SetRoutines { dir: Some("/r".into()), listed: vec![ci], broken: Vec::new() };
        m.update(set.sent_by(Origin::System));
        m.update(Action::RoutineArm { name: "ci".into(), on: true });
        assert_eq!(bypass(&m.update(Action::RoutineRun { name: "ci".into() })), Some(true));
        let id = m.routine_last("ci").map(|t| t.id).expect("a run");
        let subject = Subject::Task(id);
        m.update(Action::AgentExited { task: subject.clone() }.sent_by(Origin::System));
        // Its next start asks nothing too: without control, no message and no start.
        let answer_only = Grants { control: false, ..ALL };
        assert_eq!(m.remote_message_check(id, "push it", answer_only), Err(Refused::Unasked));
        assert_eq!(m.update(message(id, "push it").sent_by(Origin::Remote(answer_only))), vec![]);
        assert!(m.queue_of(&subject).is_empty());
        assert_eq!(m.remote_message_check(id, "push it", ALL), Ok(()));
        assert_eq!(bypass(&m.update(message(id, "push it").sent_by(Origin::Remote(ALL)))), Some(true));
        // Running so: still refused without control.
        m.update(Action::AgentStarted { task: subject, session: None, at: 1 }.sent_by(Origin::System));
        assert_eq!(m.remote_message_check(id, "and test", answer_only), Err(Refused::Unasked));
        assert_eq!(m.remote_message_check(id, "and test", ALL), Ok(()));
    }

    #[test]
    fn a_device_without_control_does_not_tell_an_agent_in_claudes_bypass_mode() {
        let mut m = Model::default();
        task(&mut m);
        let subject = Subject::Task(1);
        crate::model::tests::started(&mut m, Action::TaskTalk { id: 1 });
        m.update(Action::AgentStarted { task: subject.clone(), session: None, at: 1 }.sent_by(Origin::System));
        let answer_only = Grants { control: false, ..ALL };
        assert_eq!(m.remote_message_check(1, "go", answer_only), Ok(()));
        // Switched to it while it runs, as the CLI reports it.
        let mode = Event::Started { session: None, model: None, mode: Some(crate::routines::BYPASS.into()) };
        let idle = Event::TurnFinished { outcome: crate::transcript::Outcome::Completed };
        let events = vec![mode, idle];
        m.update(Action::AgentEvents { task: subject.clone(), events, at: 2 }.sent_by(Origin::System));
        assert_eq!(m.remote_message_check(1, "go", answer_only), Err(Refused::Unasked));
        assert_eq!(m.update(message(1, "go").sent_by(Origin::Remote(answer_only))), vec![]);
        assert_eq!(
            m.update(message(1, "go").sent_by(Origin::Remote(ALL))),
            vec![Effect::AgentSend { task: subject, text: "go".into() }]
        );
    }

    #[test]
    fn a_message_queued_without_control_is_not_sent_once_its_agent_asks_nothing() {
        let mut m = Model::default();
        task(&mut m);
        let subject = Subject::Task(1);
        crate::model::tests::started(&mut m, Action::TaskTalk { id: 1 });
        m.update(Action::AgentStarted { task: subject.clone(), session: None, at: 1 }.sent_by(Origin::System));
        let turn = |m: &mut Model, events: Vec<Event>| {
            m.update(Action::AgentEvents { task: subject.clone(), events, at: 2 }.sent_by(Origin::System))
        };
        turn(&mut m, vec![Event::TurnStarted]);
        // Queued while its turn runs, by a device without control: the agent asks then.
        let answer_only = Grants { control: false, ..ALL };
        assert_eq!(m.update(message(1, "push it").sent_by(Origin::Remote(answer_only))), vec![]);
        assert!(m.queue_of(&subject)[0].device);
        // It switches to asking nothing; its turn ends: the message waits for the user's ↵.
        let mode = Event::Started { session: None, model: None, mode: Some(crate::routines::BYPASS.into()) };
        let done = Event::TurnFinished { outcome: crate::transcript::Outcome::Completed };
        let effects = turn(&mut m, vec![mode, done]);
        assert!(!effects.iter().any(|e| matches!(e, Effect::AgentSend { .. })), "{effects:?}");
        let view = m.remote_conversation(1).unwrap();
        assert_eq!((view.queued.len(), view.held), (1, true), "on show, held");
        // With control, the same is sent as the turn ends.
        let mut m = Model::default();
        task(&mut m);
        crate::model::tests::started(&mut m, Action::TaskTalk { id: 1 });
        m.update(Action::AgentStarted { task: subject.clone(), session: None, at: 1 }.sent_by(Origin::System));
        turn(&mut m, vec![Event::TurnStarted]);
        m.update(message(1, "push it").sent_by(Origin::Remote(ALL)));
        assert!(!m.queue_of(&subject)[0].device);
        let mode = Event::Started { session: None, model: None, mode: Some(crate::routines::BYPASS.into()) };
        let done = Event::TurnFinished { outcome: crate::transcript::Outcome::Completed };
        let effects = turn(&mut m, vec![mode, done]);
        assert!(effects.contains(&Effect::AgentSend { task: subject.clone(), text: "push it".into() }), "{effects:?}");
    }

    /// Sent at once to an idle agent, its write failed: queued again as the device's, so a message after
    /// it does not let it go to an agent that asks nothing.
    #[test]
    fn a_devices_message_not_written_is_queued_again_as_its_own() {
        for control in [false, true] {
            let mut m = Model::default();
            task(&mut m);
            let subject = Subject::Task(1);
            crate::model::tests::started(&mut m, Action::TaskTalk { id: 1 });
            m.update(Action::AgentStarted { task: subject.clone(), session: None, at: 1 }.sent_by(Origin::System));
            let done = Event::TurnFinished { outcome: crate::transcript::Outcome::Completed };
            let events = |m: &mut Model, events: Vec<Event>| {
                m.update(Action::AgentEvents { task: subject.clone(), events, at: 2 }.sent_by(Origin::System))
            };
            events(&mut m, vec![done.clone()]);
            assert!(m.chat(&subject).unwrap().unheard.is_none());
            let from = Origin::Remote(Grants { control, ..ALL });
            let sent = Effect::AgentSend { task: subject.clone(), text: "push it".into() };
            assert_eq!(m.update(message(1, "push it").sent_by(from)), vec![sent.clone()]);
            let failed = Action::AgentSendFailed { task: subject.clone(), text: "push it".into(), images: vec![] };
            m.update(failed.sent_by(Origin::System));
            assert_eq!(m.queue_of(&subject)[0].device, !control);
            // The user's own, not written either, stays theirs.
            let own = Action::AgentSendFailed { task: subject.clone(), text: "mine".into(), images: vec![] };
            m.update(own.sent_by(Origin::System));
            assert!(!m.queue_mut(&subject).unwrap().remove(0).device);
            let mode = Event::Started { session: None, model: None, mode: Some(crate::routines::BYPASS.into()) };
            events(&mut m, vec![mode, done]);
            let mut effects = Vec::new();
            m.call_send(&subject, "and the docs".into(), Vec::new(), &mut effects);
            assert_eq!(effects.contains(&sent), control, "{effects:?}");
        }
    }

    /// By its place, not its value: a theme may make white dark.
    #[test]
    fn an_ansi_colours_tone_is_its_name() {
        assert_eq!(
            [0, 1, 2, 7, 8, 10, 14, 15].map(super::ansi_tone),
            ["dim", "red", "green", "default", "dim", "green", "cyan", "default"]
        );
    }

    #[test]
    fn a_colour_is_one_of_a_few_tones() {
        let tones =
            [0xcd0000, 0x00cd00, 0xcdcd00, 0x0000ee, 0xcd00cd, 0x00cdcd, 0xe5e5e5, 0x000000, 0x7f7f7f, 0xff8700];
        assert_eq!(
            tones.map(tone),
            ["red", "green", "yellow", "blue", "magenta", "cyan", "default", "dim", "dim", "yellow"]
        );
    }

    #[test]
    fn a_web_address_loses_its_query_and_fragment() {
        assert_eq!(bare_url("https://example.com/a?token=1#x"), "https://example.com/a");
        assert_eq!(bare_url("http://h/"), "http://h/");
        assert_eq!(bare_url("https://me:pw@h.com/a@b?x"), "https://h.com/a@b");
    }
}
