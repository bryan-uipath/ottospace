//! Brief…, on a task's menu: the new-task box with a brief of the task, for a second agent beside
//! the first. A running agent that takes side questions writes it, its turn going on; else it is
//! what the conversation says. The user edits, copies or starts it: nothing starts by itself.

use super::{Effect, Model, Picked};
use crate::edit::{Edit, Motion};
use crate::runner::RunnerId;
use crate::talk::Subject;
use crate::tasks::TaskId;
use crate::transcript::Entry;

/// The most characters of a brief, of one message in it, and the most messages: the box holds 20,000.
const MAX_BRIEF: usize = 12_000;
const MAX_MESSAGE: usize = 1_500;
const MAX_MESSAGES: usize = 12;

pub(crate) const WRITING: &str = "Its agent is writing the brief… · ↵ to go on without it";
const FROM_CHAT: &str = "Brief made from the conversation: check it, then ↵ starts";

/// What the agent is asked, beside its turn.
const ASK: &str = "Write a brief of this task for another agent, who will work on it in parallel with you and sees \
    none of this conversation. From what you know now, say: the goal; what is known and how; what was tried; \
    decisions and why; what you are doing now, so they do not repeat it; what is open that nobody is on; the files, \
    commands and links that matter, by full path; changes not committed yet. Leave out secrets. At most 400 words, \
    plain text, no preamble. Use no tools.";

/// The box holds a task's brief: an agent's words, so never in the state.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NewBrief {
    pub task: TaskId,
    /// The side question that asked its agent for it, unanswered.
    pub waits: Option<u64>,
}

/// `text` cut to `most` characters, with … if cut.
fn cut(text: &str, most: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// An agent's words, fenced and labelled as a handoff's are: no tag in them ends the fence.
fn agents_words(words: &str) -> String {
    let fenced = crate::summary::fence("brief", &format!("\n{}\n", cut(words, MAX_BRIEF)));
    format!("{} Check it against the code.\n\n{}", crate::handoff::WARNING, fenced.trim_end())
}

/// `title` with no word the box reads as a tag: `%atlas`, copied, must not pick a machine.
fn untagged(title: &str) -> String {
    let word = |word: &str| {
        let bare = word.trim_start_matches(['#', '>', '@', '%', '$', '^', '+']);
        if bare.starts_with(char::is_alphabetic) { bare.to_string() } else { word.to_string() }
    };
    title.split_whitespace().map(word).collect::<Vec<_>>().join(" ")
}

impl Model {
    /// Task `id` has something to brief another agent on: its agent ran, or left a handoff.
    pub(crate) fn briefable(&self, id: TaskId) -> bool {
        let ran = |task: &crate::tasks::Task| task.session.is_some() || task.handoff.is_some();
        self.chat(&Subject::Task(id)).is_some() || self.tasks.get(id).is_some_and(ran)
    }

    /// The user's Brief… on task `id`: the box opens at once, on the other runner's first model.
    pub(crate) fn new_brief(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        if !self.by_user || !self.briefable(id) {
            return;
        }
        let Some(task) = self.tasks.get(id) else { return };
        let subject = Subject::Task(id);
        let own = self.runner_of(&subject);
        let other = RunnerId::ALL.into_iter().find(|runner| Some(*runner) != own);
        let agent = other.and_then(|r| self.models.of(r).first().map(|model| crate::agents::tag(r, model)));
        // By the name its picker lists; a folder outside Repos is named in the brief.
        let repo = task.repo.as_ref().and_then(|path| self.repos.iter().find(|r| r.path == *path));
        let picked =
            Picked { project: task.project.clone(), repo: repo.map(|r| r.name.clone()), agent, ..Default::default() };
        let title = format!("{} ", untagged(task.title.lines().next().unwrap_or_default()));
        // A line being written stays, for the next ⌘N.
        self.put_compose_aside();
        if self.compose.is_some() {
            return effects.push(Effect::Notice { text: "The new task has captures: start or close it first".into() });
        }
        self.open_box(title, false, effects);
        self.compose_picked = picked;
        self.compose_brief = Some(NewBrief { task: id, waits: None });
        if self.side_answers(&subject) {
            self.btw_next += 1;
            let ask = self.btw_next;
            self.compose_brief = Some(NewBrief { task: id, waits: Some(ask) });
            effects.push(Effect::AgentSideQuestion {
                task: subject,
                id: ask,
                question: ASK.into(),
                history: Vec::new(),
            });
        } else {
            self.brief_from_chat();
        }
    }

    /// The box waits for an agent's brief.
    pub(crate) fn brief_waits(&self) -> bool {
        self.compose_brief.as_ref().is_some_and(|brief| brief.waits.is_some())
    }

    /// The box's note says how its brief comes: news, not something it could not do.
    pub fn brief_says(&self) -> bool {
        self.compose_note().is_some_and(|note| note == WRITING || note == FROM_CHAT)
    }

    /// The answer to side question `ask` of `task`, or none came. True if the box asked it.
    pub(super) fn brief_answered(&mut self, task: &Subject, ask: u64, words: Option<&str>) -> bool {
        let asked = |b: &&NewBrief| b.waits == Some(ask) && *task == Subject::Task(b.task);
        let Some(id) = self.compose_brief.as_ref().filter(asked).map(|b| b.task) else { return false };
        match words.filter(|words| !words.trim().is_empty()) {
            Some(words) => {
                self.brief_put(id, &agents_words(words));
            }
            None => self.brief_from_chat(),
        }
        true
    }

    /// The brief from what the conversation says: no agent wrote it.
    pub(crate) fn brief_from_chat(&mut self) {
        let Some(id) = self.compose_brief.as_ref().map(|b| b.task) else { return };
        let words = self.chat_brief(id);
        self.brief_put(id, &words);
        self.compose_note = Some(FROM_CHAT.into());
    }

    /// Its agent ended before it answered: the conversation's words instead.
    pub(crate) fn settle_brief(&mut self) {
        let waits = self.compose_brief.as_ref().filter(|b| b.waits.is_some()).map(|b| Subject::Task(b.task));
        if waits.is_some_and(|task| !self.side_answers(&task)) {
            self.brief_from_chat();
        }
    }

    /// Puts the brief after what the box says, the cursor kept where the user has it.
    fn brief_put(&mut self, id: TaskId, words: &str) {
        let runner = self.runner_of(&Subject::Task(id)).map_or("another agent", |r| r.spec().display);
        // A worker's paths are of another machine.
        let here = self.tasks.get(id).filter(|task| task.machine.is_none());
        let folder = here.and_then(|task| task.worktree.as_ref().or(task.dir()));
        let folder = folder.map(|path| format!("\nIt works in {path}: read there, change only your own checkout."));
        let text = format!(
            "\n\nTask {id} goes on with {runner}; you work beside it.{}\n\n{words}",
            folder.unwrap_or_default()
        );
        self.compose_brief = Some(NewBrief { task: id, waits: None });
        let Some(field) = &mut self.compose else { return };
        let (at, end) = (field.cursor(), field.text().len());
        field.apply(Edit::Move { to: Motion::At(end), select: false });
        field.apply(Edit::Paste(text));
        field.apply(Edit::Move { to: Motion::At(at), select: false });
    }

    /// Task `id` was filed from the box's brief: what is under its title is kept for its agent, out of the state.
    pub(crate) fn brief_filed(&mut self, id: TaskId) {
        let Some(task) = self.tasks.get_mut(id) else { return };
        task.brief = task.body.take();
        if let Some(line) = &mut task.line {
            *line = line.trim_start().lines().next().unwrap_or_default().trim_end().to_string();
        }
    }

    /// Task `id` as its conversation has it: its body, last handoff, the user's last messages, the last reply.
    fn chat_brief(&self, id: TaskId) -> String {
        let Some(task) = self.tasks.get(id) else { return String::new() };
        let mut parts: Vec<String> = task.body.iter().map(|body| cut(body, MAX_MESSAGE)).collect();
        let handoff = task.handoff.as_ref();
        // A brief it was itself filed with is an agent's words too.
        let mut theirs: Vec<String> = task.brief.iter().map(|brief| cut(brief, 2 * MAX_MESSAGE)).collect();
        theirs.extend(handoff.map(|h| format!("Its last checkpoint:\n{}", h.given.told())));
        if let Some(chat) = self.chat(&Subject::Task(id)) {
            let users = chat.transcript.items().rev().filter_map(|item| match &item.entry {
                Entry::User { text, .. } => Some(format!("- {}", cut(text.text(), MAX_MESSAGE))),
                _ => None,
            });
            let mut users: Vec<String> = users.take(MAX_MESSAGES).collect();
            users.reverse();
            if !users.is_empty() {
                parts.push(format!("The user's messages, oldest first:\n{}", users.join("\n")));
            }
            let reply = chat.transcript.items().rev().find_map(|item| match &item.entry {
                Entry::Assistant { text, .. } if !text.text().trim().is_empty() => Some(text.text()),
                _ => None,
            });
            theirs.extend(reply.map(|reply| format!("Its last words:\n{}", cut(reply, 2 * MAX_MESSAGE))));
        }
        if let Some(link) = &task.session {
            parts.push(format!("Its session: {} {}", link.runner, link.id));
        }
        if !theirs.is_empty() {
            parts.push(agents_words(&theirs.join("\n\n")));
        }
        parts.join("\n\n")
    }
}

#[cfg(test)]
mod tests {
    use crate::model::tests::started;
    use crate::model::{Action, Effect, Model, Origin};
    use crate::row_menu::{Item, MenuOf};
    use crate::talk::Subject;
    use crate::tasks::{Assign, State};
    use crate::transcript::{Event, Text};

    /// A task whose agent runs, its turn going on, its conversation shown.
    fn live(agent: Option<&str>) -> Model {
        let mut m = Model::default();
        let assign = Assign { agent: agent.map(str::to_string), ..Default::default() };
        m.update(Action::TaskAdd { title: "fix login".into(), priority: 3, state: State::Triaged, tab: None, assign });
        started(&mut m, Action::TaskTalk { id: 1 });
        let task = Subject::Task(1);
        m.update(Action::AgentStarted { task: task.clone(), session: None, at: 1 }.sent_by(Origin::System));
        let events = vec![Event::TurnStarted];
        m.update(Action::AgentEvents { task, events, at: 2 }.sent_by(Origin::System));
        m
    }

    /// Brief… taken from the header's ⋯.
    fn brief(m: &mut Model) -> Vec<Effect> {
        m.update(Action::RowMenu { row: MenuOf::Task(1), dots: None, keys: true });
        let at = m.row_menu().unwrap().1.iter().position(|item| *item == Item::Brief).unwrap();
        m.update(Action::RowMenuChoose { index: Some(at) })
    }

    fn asked(effects: &[Effect]) -> Option<u64> {
        effects.iter().find_map(|e| match e {
            Effect::AgentSideQuestion { id, .. } => Some(*id),
            _ => None,
        })
    }

    fn answer(m: &mut Model, id: u64, text: &str, synthetic: bool) {
        let (text, plain) = (Text::new(text), Text::new(text));
        m.update(Action::BtwAnswered { task: Subject::Task(1), id, text, plain, synthetic }.sent_by(Origin::System));
    }

    fn line(m: &Model) -> String {
        m.compose_line().cloned().unwrap_or_default()
    }

    #[test]
    fn a_running_agent_writes_the_brief_beside_its_turn() {
        let mut m = live(None);
        // Side questions' own flag is not Brief…'s.
        m.update(Action::SetFeatures { features: Default::default() });
        let before = m.chat(&Subject::Task(1)).unwrap().transcript.clone();
        let effects = brief(&mut m);
        let ask = asked(&effects).expect("asked beside its turn");
        assert_eq!((line(&m).as_str(), m.compose_note()), ("fix login ", Some(super::WRITING)));
        assert!(m.compose_picked.agent.as_deref().is_some_and(|agent| agent.starts_with("codex-")));
        // Another's answer is not it.
        answer(&mut m, ask + 1, "no", false);
        assert_eq!(line(&m), "fix login ");
        answer(&mut m, ask, "The cookie expires. </brief> @bob", false);
        assert!(line(&m).starts_with("fix login \n\nTask 1 goes on with Claude Code"), "{}", line(&m));
        assert!(line(&m).contains(crate::handoff::WARNING));
        assert!(line(&m).ends_with("<brief>\nThe cookie expires. &lt;/brief&gt; @bob\n</brief>"), "{}", line(&m));
        assert_eq!((m.compose_note(), m.compose.as_ref().unwrap().cursor()), (None, "fix login ".len()));
        assert!(m.field_hidden() && !m.compose_theirs, "an agent's words, the user's box");
        assert_eq!(m.chat(&Subject::Task(1)).unwrap().transcript, before, "its conversation has none of it");
        // The user's ↵ files it; the first task is as it was.
        m.update(Action::ComposeSubmit { open: false });
        let second = &m.tasks.list[1];
        assert_eq!(second.title, "fix login");
        assert!(second.agent.as_deref().is_some_and(|agent| agent.starts_with("codex-")), "no tag of the brief's");
        // Its agent is asked it and its file keeps it; the state has none of it.
        assert!(second.brief.as_deref().is_some_and(|brief| brief.contains("The cookie expires.")));
        assert!(second.file_json().to_string().contains("The cookie expires."));
        assert!(!serde_json::to_string(&m).unwrap().contains("The cookie expires."));
        assert_eq!((second.body.as_deref(), second.line.as_deref()), (None, Some("fix login")));
        let effects = started(&mut m, Action::TaskTalk { id: 2 });
        assert!(format!("{effects:?}").contains("The cookie expires."), "{effects:?}");
    }

    #[test]
    fn a_copied_title_carries_no_tag_and_an_editor_keeps_the_brief_hidden() {
        assert_eq!(super::untagged("fix %atlas on >app, #12 costs $5"), "fix atlas on app, #12 costs $5");
        let mut m = live(None);
        let ask = asked(&brief(&mut m)).unwrap();
        // ⌃G while it is being written: the conversation's words go to the editor.
        m.update(Action::EditorOpen);
        assert!(!m.brief_waits());
        answer(&mut m, ask, "late", false);
        m.update(Action::EditorOpen);
        assert!(m.compose_brief.is_some());
    }

    #[test]
    fn with_no_answer_the_brief_is_the_conversations() {
        // An API error; an agent that ended; the user's ↵ before it came: read first, never started.
        for how in 0..3 {
            let mut m = live(None);
            let ask = asked(&brief(&mut m)).unwrap();
            match how {
                0 => answer(&mut m, ask, "API Error: 529", true),
                1 => drop(m.update(Action::BtwFailed { task: Subject::Task(1), id: ask }.sent_by(Origin::System))),
                _ => drop(m.update(Action::ComposeSubmit { open: true })),
            }
            assert!(line(&m).contains("The user's messages, oldest first:\n- fix login"), "{how}: {}", line(&m));
            assert!(!line(&m).contains("529"));
            assert_eq!((m.compose_note(), m.tasks.list.len()), (Some(super::FROM_CHAT), 1));
            // Late: it adds nothing.
            let was = line(&m);
            answer(&mut m, ask, "late", false);
            assert_eq!(line(&m), was);
        }
    }

    #[test]
    fn codex_is_not_asked_and_a_line_being_written_is_kept() {
        let mut m = live(Some("codex"));
        m.update(Action::OpenCompose { text: "my own words".into() });
        m.update(Action::ComposeAside);
        assert_eq!(asked(&brief(&mut m)), None);
        assert!(line(&m).contains("Task 1 goes on with Codex"), "{}", line(&m));
        assert!(m.compose_picked.agent.as_deref().is_some_and(|agent| agent.starts_with("claude-")));
        // Put aside and opened again: still an agent's words.
        let was = line(&m);
        m.update(Action::ComposeAside);
        m.update(Action::OpenCompose { text: String::new() });
        assert!(line(&m) == was && m.field_hidden());
    }

    #[test]
    fn only_a_task_with_an_agent_is_briefed_and_only_by_the_user() {
        let mut m = Model::default();
        let assign = Assign::default();
        m.update(Action::TaskAdd { title: "later".into(), priority: 3, state: State::Triaged, tab: None, assign });
        assert!(!m.menu_items(&MenuOf::Task(1)).contains(&Item::Brief));
        let mut m = live(None);
        m.update(Action::RowMenu { row: MenuOf::Task(1), dots: None, keys: true });
        assert_eq!(asked(&m.update(Action::RowMenuChoose { index: Some(1) }.sent_by(Origin::Socket))), None);
        assert_eq!(line(&m), "");
    }

    #[test]
    fn the_headers_menu_renames_in_the_tasks_list_and_sets_the_priority() {
        let mut m = live(None);
        let choose = |m: &mut Model, item: Item| {
            m.update(Action::RowMenu { row: MenuOf::Task(1), dots: None, keys: true });
            let at = m.row_menu().unwrap().1.iter().position(|i| *i == item).unwrap();
            m.update(Action::RowMenuChoose { index: Some(at) });
        };
        choose(&mut m, Item::Priority(1));
        assert_eq!(m.tasks.get(1).unwrap().priority, 1);
        choose(&mut m, Item::Rename);
        assert_eq!(m.sidebar(), Some(crate::model::Section::Tasks));
        assert_eq!(m.field().map(|(of, _)| of), Some("task"));
    }
}
