//! `@` in a running task's composer: a dropdown of the agents its model menu hands it to
//! (`talk_agents`), and on ↵ one tag hands the task over at that message (step 10's handover).
//! Two tags or more call each (`calls` flag, `rounds.rs`); with it off, sent as typed, said once.

use super::chat::{Chat, Handover};
use super::{Action, Effect, Menu, Model};
use crate::complete::{self, Candidate, Dropdown};
use crate::compose;
use crate::edit::{Edit, Motion};
use crate::talk::Subject;

/// What the composer says once after a message that tagged two agents or more.
pub const SEVERAL: &str = "a call of several agents comes later: sent as typed";

/// ↵ on another model's alias while messages wait for the one picked.
const NEXT_TAKEN: &str = "Messages wait for the model picked before: send this once they have gone";

/// Why a tag's message waits: another agent takes the task at a message held already.
const TAKEN: &str = "another agent takes this task at a message already held: send this after";

/// Why a tag's message waits: its agent is stopping.
const STOPPING: &str = "the agent is stopping: tag another once it has";

/// The user's act on the composer's `@` dropdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mention {
    /// ↑ (-1) or ↓ (1).
    Move { delta: i32 },
    /// ↵, ⇥ or a click: row `index` in the draft.
    Take { index: usize },
    /// Esc: closed for this tag.
    Close,
}

/// What ↵ on a draft that tags agents does before it sends.
enum Plan {
    /// One agent, not the task's own: it takes the task at this message, the draft as `text`.
    Hand { id: crate::tasks::TaskId, key: String, text: String },
    /// The task's own agent: a pick of another waiting is taken back.
    Own { id: crate::tasks::TaskId, key: String },
    /// Its own runner's alias (`@fable` in a Claude task): it goes on with that model, the draft as `text`.
    Switch { model: String, text: String },
    /// A machine: it moves there, the words left (`text`, maybe none) its first message there.
    Move { id: crate::tasks::TaskId, worker: crate::workers::WorkerId, text: String },
    /// Two or more: each is called on this message.
    Round { id: crate::tasks::TaskId, members: Vec<crate::call::Member> },
    /// The same, `calls` off: sent as typed, said once.
    Several,
    /// Not sent: why.
    Refuse(&'static str),
}

/// The word an agent is tagged by: `bob`, `worker`, `codex-gpt-6-astra`.
fn word(to: &Handover) -> &str {
    to.key.strip_prefix(['@', '%']).unwrap_or(&to.key)
}

/// The key the model menu hands the task to it by: an alias's (`astra`), its model's.
fn menu_key(to: &Handover) -> &str {
    if to.colour.is_none() && !to.is_machine() { &to.tag } else { &to.key }
}

/// The mark it is tagged with: a machine's `%`, else `@`.
fn mark(to: &Handover) -> char {
    if to.is_machine() { '%' } else { '@' }
}

/// The agents `text` tags, in order, each once: `@bob, see @ana.` tags bob and ana. A word is a
/// tag only at a word's start and only if it names one of `agents`, whatever its case.
pub(super) fn tagged<'a>(text: &str, agents: &'a [Handover]) -> Vec<&'a Handover> {
    let mut found: Vec<&Handover> = Vec::new();
    for raw in text.split_whitespace() {
        let Some(sign) = raw.chars().next().filter(|c| matches!(c, '@' | '%')) else { continue };
        let name = &raw[1..];
        let name = name.trim_end_matches(compose::clause_end);
        let Some(to) = agents.iter().find(|to| mark(to) == sign && word(to).eq_ignore_ascii_case(name)) else {
            continue;
        };
        if !found.iter().any(|seen| seen.key == to.key) {
            found.push(to);
        }
    }
    found
}

/// `text` without the tag of `to` that leads it: `@bob, fix it` → `fix it`. A tag alone stays:
/// the message must say something.
fn untagged(text: &str, to: &Handover) -> String {
    let trimmed = text.trim_start();
    let lead = trimmed.split_whitespace().next().unwrap_or("");
    let rest = trimmed[lead.len()..].trim_start();
    let named = lead.strip_prefix(mark(to)).map(|name| name.trim_end_matches(compose::clause_end));
    match named {
        Some(name) if name.eq_ignore_ascii_case(word(to)) && !rest.is_empty() => rest.to_string(),
        _ => text.to_string(),
    }
}

impl Model {
    /// The shown composer while `@` may finish there: a running task's, with the keyboard, no card
    /// or side question taking its keys, nothing selected or being composed by an input method.
    fn mention_chat(&self) -> Option<&Chat> {
        let waits = |chat: &&Chat| chat.subject.task().is_some_and(|id| self.call_waits(id));
        let runs = |chat: &&Chat| chat.transcript.live && !chat.transcript.preview;
        let chat = self.shown_draft_chat().filter(|chat| runs(chat) || waits(chat))?;
        chat.subject.task()?;
        let field = &chat.draft;
        let plain = field.selection().is_empty() && field.marked().is_none();
        (plain && self.talk_typing() && !chat.deny && !chat.answers_other()).then_some(chat)
    }

    /// The `@` tag at the shown composer's cursor: where it starts and what is typed of it.
    fn mention_at(&self) -> Option<(usize, char, String)> {
        let field = &self.mention_chat()?.draft;
        let before = &field.text()[..field.cursor()];
        let (mark, typed) = compose::completing(before).filter(|(mark, _)| matches!(mark, '@' | '%'))?;
        Some((compose::completion(before, "").0.start, mark, typed))
    }

    /// Whom `@` may name in `subject`'s composer: the call's members while they work, else whom the
    /// model menu hands the task to.
    fn mention_agents(&self, subject: &Subject) -> Vec<Handover> {
        match self.everyone(subject) {
            Some(_) => self.call_tags(subject),
            None => self.talk_targets(subject),
        }
    }

    /// The composer's `@` dropdown while its cursor is in a tag and Esc has not closed it: the
    /// agents of the model menu, the likelier first. Only names a tag reads back as itself.
    pub(crate) fn mention_menu(&self) -> Option<Dropdown> {
        let key = self.mention_at()?;
        let subject = self.mention_chat()?.subject.clone();
        let mine = self.mention_of.as_ref() == Some(&subject);
        if mine && self.mention.key.as_ref() == Some(&key) && self.mention.dismissed {
            return None;
        }
        let candidates = self.mention_agents(&subject).into_iter();
        let candidates = candidates.filter(|to| mark(to) == key.1 && compose::taggable(key.1, word(to)));
        let candidates = candidates.map(|to| {
            let name = word(&to).to_string();
            let kind = if mark(&to) == '%' { "machine" } else { "agent" };
            // The worker says what it runs; a saved agent its kind; a model its runner's name for it.
            let detail = match () {
                // Why it would not go, before it is picked.
                _ if mark(&to) == '%' => {
                    let fits = subject.task().zip(self.mover(&to.key)).map(|(id, worker)| self.move_fits(id, worker));
                    fits.and_then(Result::err).unwrap_or_else(|| "moves this task there".into())
                }
                _ if to.key == super::personas::WORKER => format!("default · {}", to.tag),
                _ if to.name.eq_ignore_ascii_case(&name) => self.agent_kind(&to.tag),
                _ => to.name,
            };
            Candidate { name, kind, detail }
        });
        let (start, mark, typed) = key.clone();
        let rows = complete::rows(&typed, candidates.collect());
        if rows.is_empty() {
            return None;
        }
        let same = mine && self.mention.key.as_ref().is_some_and(|(at, ..)| *at == start);
        let moved =
            self.mention.moved.as_ref().filter(|_| same).and_then(|name| rows.iter().position(|r| r.name == *name));
        let selected = complete::selected(moved, &typed, false, &rows);
        Some(Dropdown { mark, typed, start, rows, selected, note: None, stale: false })
    }

    /// A row's colour, as the model menu draws it: an agent's own (`theme::IDENTITY`), none for a model.
    pub(crate) fn mention_colour(&self, name: &str) -> Option<u8> {
        let subject = self.mention_chat()?.subject.clone();
        self.mention_agents(&subject).into_iter().find(|to| word(to) == name).and_then(|to| to.colour)
    }

    /// The draft's word under the cursor and what row `index` puts there, if that changes it.
    fn mention_taking(&self, index: usize) -> Option<(std::ops::Range<usize>, String)> {
        let row = self.mention_menu()?.rows.into_iter().nth(index)?;
        let field = &self.mention_chat()?.draft;
        let (word, text) = compose::completion_at(field.text(), field.cursor(), &row.name);
        let changes = field.text().get(word.clone()) != Some(text.trim_end());
        (changes && field.fits(word.clone(), &text)).then_some((word, text))
    }

    /// The composer's keys while its dropdown shows: ↑ ↓ move, ↵ and ⇥ take, Esc closes. A tag
    /// spelled out already takes nothing: ↵ sends.
    pub fn mention_key(&self, key: &str, mods: crate::keys::Mods) -> Option<Action> {
        let menu = self.mention_menu()?;
        let bare = !mods.cmd && !mods.ctrl && !mods.alt && !mods.shift;
        let index = menu.selected.unwrap_or(0);
        let act = match key {
            "up" if bare => Mention::Move { delta: -1 },
            "down" if bare => Mention::Move { delta: 1 },
            "enter" | "tab" if bare && self.mention_taking(index).is_some() => Mention::Take { index },
            "escape" => Mention::Close,
            _ => return None,
        };
        Some(Action::TalkMention { act })
    }

    /// True while ↵ held down must send nothing: the dropdown shows, or the tag before the cursor
    /// was just finished (`@bob `), the repeat of the ↵ that took it.
    pub fn mention_holds(&self) -> bool {
        let Some(chat) = self.mention_chat() else { return false };
        let before = &chat.draft.text()[..chat.draft.cursor()];
        let last = before.ends_with(' ').then(|| before.split_whitespace().last()).flatten();
        let agents = self.mention_agents(&chat.subject);
        let finished = last.is_some_and(|last| tagged(last, &agents).len() == 1);
        finished || self.mention_menu().is_some()
    }

    pub(super) fn mention_act(&mut self, act: Mention) {
        let Some(menu) = self.mention_menu() else { return };
        self.mention_of = self.mention_chat().map(|chat| chat.subject.clone());
        match act {
            Mention::Move { delta } => {
                let to = complete::moved(menu.selected, delta, menu.rows.len());
                let moved = to.and_then(|at| menu.rows.get(at)).map(|row| row.name.clone());
                self.mention = Menu { key: self.mention_at(), dismissed: false, moved };
            }
            Mention::Close => self.mention = Menu { key: self.mention_at(), dismissed: true, moved: None },
            Mention::Take { index } => {
                let Some((word, text)) = self.mention_taking(index) else { return };
                let Some(chat) = self.shown_draft_chat_mut() else { return };
                chat.draft.splice(word, &text);
                // A space was there already: the cursor goes past it, out of the tag.
                if !text.ends_with(' ') {
                    chat.draft.apply(Edit::Move { to: Motion::Right, select: false });
                }
                self.mention = Menu::default();
            }
        }
    }

    /// An edit of the draft: off the tag Esc closed, a new `@` there opens the dropdown again.
    pub(super) fn mention_edited(&mut self) {
        let at = self.mention_at().map(|(start, ..)| start);
        if self.mention.key.as_ref().map(|(start, ..)| *start) != at {
            self.mention = Menu::default();
        }
    }

    /// The composer's hint after a message that tagged several agents, until the draft changes.
    pub fn mention_hint(&self, subject: &Subject) -> Option<&'static str> {
        (self.several.as_ref() == Some(subject)).then_some(SEVERAL)
    }

    /// What ↵ does with two tags or more in a running task's draft, its agent up or ended: a round. None: not one.
    fn round_plan(&self) -> Option<Plan> {
        let chat = self.shown_draft_chat().filter(|chat| !chat.transcript.preview && !chat.deny)?;
        let id = chat.subject.task().filter(|id| self.tasks.host(*id) == *id)?;
        let begun = chat.transcript.live || self.tasks.get(id).is_some_and(|task| task.session.is_some());
        // A call from the new-task box at work: its tags pick which of its agents hear this (`call_say`).
        let boxed = self.call_waits(id) && self.tasks.get(id)?.board.as_ref()?.round.is_none();
        if !self.features.on(crate::features::Feature::Calls) || !begun || boxed {
            return None;
        }
        // Its own runner's models too: a member is an agent of its own.
        let mut agents = self.every_agent(&chat.subject);
        let models = crate::runner::RunnerId::ALL.into_iter().flat_map(|of| {
            self.models.of(of).iter().map(move |id| (crate::agents::tag(of, id), crate::agents::tag(of, id)))
        });
        let aliases = self.models.aliases().into_iter().filter(|(name, ..)| self.alias(name).is_some());
        let aliases = aliases.map(|(name, runner, id)| (name, crate::agents::tag(runner, &id)));
        agents.extend(aliases.chain(models).map(|(key, tag)| Handover { name: key.clone(), key, tag, colour: None }));
        agents.extend(self.movers(id).into_iter().map(super::sending::as_target));
        match self.round_called(id, &tagged(chat.draft.text(), &agents)) {
            Err(why) => Some(Plan::Refuse(why)),
            Ok(members) => (!members.is_empty()).then_some(Plan::Round { id, members }),
        }
    }

    /// The shown draft, which tags `members`, waits for its turn as any message and then calls them
    /// (`round_start`). Not taken (no room in the queue, a comment's picture still kept): it stays.
    fn round_send(&mut self, id: crate::tasks::TaskId, members: Vec<crate::call::Member>, effects: &mut Vec<Effect>) {
        let subject = Subject::Task(id);
        let Some(chat) = self.chat(&subject) else { return };
        let (text, live) = (chat.draft.text().to_string(), chat.transcript.live);
        if chat.commenting > 0 || self.edits(&subject) {
            return self.chat_act(Action::TalkSend, effects);
        }
        let waits = !self.stopped(&subject) && self.reply_waits(&subject);
        let first = self.queue_of(&subject).is_empty();
        if !self.enqueue(&subject, text, self.draft_images(&subject), effects) {
            return;
        }
        if let Some(queued) = self.queue_mut(&subject).and_then(|queue| queue.last_mut()) {
            queued.calls = members;
        }
        self.clear_draft(&subject);
        if waits {
            return self.in_line(&subject, effects);
        }
        // Behind messages the user's stop held, it waits with them.
        if let Some(chat) = self.chat_mut(&subject).filter(|_| first || !live) {
            (chat.lined, chat.held) = (false, false);
        }
        match live {
            true => self.send_queued(&subject, effects),
            false => self.talk_to(subject, true, effects),
        }
    }

    /// What the shown draft's tags make of ↵. None: no agent tagged, or not a running task's.
    fn mention_plan(&self) -> Option<Plan> {
        let chat = self.shown_draft_chat().filter(|chat| chat.transcript.live && !chat.deny)?;
        let (subject, text) = (&chat.subject, chat.draft.text());
        let id = subject.task()?;
        let agents = self.talk_targets(subject);
        let tags = tagged(text, &agents);
        let other = |key: &str| self.handing(id).is_some_and(|h| h.armed && h.to.key != key);
        Some(match tags.as_slice() {
            [] => return None,
            [to] if self.handover_own(id, &to.key) => Plan::Own { id, key: to.key.clone() },
            [_] if self.is_ending(subject) => Plan::Refuse(STOPPING),
            [to] if other(menu_key(to)) => Plan::Refuse(TAKEN),
            // One model waits for the turn's end, with messages for it: a second would take them.
            [to] if let Some(model) = self.alias_switch(subject, to)
                && chat.model_next.as_ref().is_some_and(|next| *next != model)
                && !self.queue_of(subject).is_empty() =>
            {
                Plan::Refuse(NEXT_TAKEN)
            }
            [to] if let Some(model) = self.alias_switch(subject, to) => {
                Plan::Switch { model, text: untagged(text, to) }
            }
            [to] if mark(to) == '%' => {
                let alone = text.split_whitespace().count() == 1;
                let text = if alone { String::new() } else { untagged(text, to) };
                Plan::Move { id, worker: self.mover(&to.key)?, text }
            }
            [to] => Plan::Hand { id, key: menu_key(to).to_string(), text: untagged(text, to) },
            _ => Plan::Several,
        })
    }

    /// The user's ↵ or ⌘↵ on a draft that tags agents (`mention_plan`), then the send itself
    /// (`chat_act`). A handover set up for a message that was not sent (the queue full) is undone.
    pub(super) fn mention_send(&mut self, action: Action, effects: &mut Vec<Effect>) {
        let Some(subject) = self.shown_draft_chat().map(|chat| chat.subject.clone()) else {
            return self.chat_act(action, effects);
        };
        self.several = None;
        let sent = |m: &Model| m.chat(&subject).is_none_or(|chat| chat.draft.text().trim().is_empty());
        match self.round_plan().or_else(|| self.mention_plan()) {
            Some(Plan::Round { id, members }) => self.round_send(id, members, effects),
            None => self.chat_act(action, effects),
            Some(Plan::Refuse(why)) => effects.push(Effect::Notice { text: why.into() }),
            Some(Plan::Own { id, key }) => {
                if self.handing(id).is_some() {
                    self.handoff_continue(id, Some(key), effects);
                }
                self.chat_act(action, effects);
            }
            Some(Plan::Switch { model, text }) => {
                // Not sent: neither the model nor the draft changes.
                let pending = self.chat(&subject).is_some_and(|chat| chat.commenting > 0);
                if pending || !self.queue_room(&subject, &text) {
                    return self.chat_act(action, effects);
                }
                self.chat_act(Action::TalkModel { model }, effects);
                // The switch waits for the turn's end: so do the words, ⌘↵ too, never said to the model before it.
                let waits = self.chat(&subject).is_some_and(|chat| chat.model_next.is_some());
                let action = if waits { Action::TalkSend } else { action };
                if let Some(chat) = self.chat_mut(&subject) {
                    let all = 0..chat.draft.text().len();
                    chat.draft.splice(all, &text);
                }
                self.chat_act(action, effects);
            }
            Some(Plan::Several) => {
                self.chat_act(action, effects);
                if sent(self) {
                    self.several = Some(subject);
                }
            }
            // Set going first, so the words wait for the agent there, never this one.
            Some(Plan::Move { id, worker, text }) => {
                if !self.task_move(id, worker, effects) {
                    return;
                }
                if let Some(chat) = self.chat_mut(&subject) {
                    let all = 0..chat.draft.text().len();
                    chat.draft.splice(all, &text);
                }
                if !text.is_empty() {
                    self.chat_act(action, effects);
                }
            }
            Some(Plan::Hand { id, key, text }) => {
                let (draft, was) = (self.chat(&subject).map(|chat| chat.draft.clone()), self.handing(id).cloned());
                if let Some(chat) = self.chat_mut(&subject) {
                    let all = 0..chat.draft.text().len();
                    chat.draft.splice(all, &text);
                }
                self.handoff_continue(id, Some(key), effects);
                self.chat_act(action, effects);
                if !sent(self) {
                    if let (Some(chat), Some(draft)) = (self.chat_mut(&subject), draft) {
                        chat.draft = draft;
                    }
                    self.handing.retain(|handing| handing.task != id);
                    self.handing.extend(was);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::chat::tests::{events, second, texts, two_live, typed};
    use crate::model::{Action, Origin};
    use crate::transcript::{Event, Outcome};

    fn with_bob() -> (Model, Subject) {
        let mut m = two_live();
        let saved = vec![
            crate::agents::Saved::new("bob".into(), Some("codex"), None, "Be Bob."),
            crate::agents::Saved::new("ana".into(), Some("claude"), None, "Be Ana."),
        ];
        m.update(Action::SetSavedAgents { saved, dir: None }.sent_by(Origin::System));
        let two = second(&m);
        m.update(Action::TaskTalk { id: two.task().unwrap() });
        (m, two)
    }

    fn asks(effects: &[Effect]) -> bool {
        effects.iter().any(|e| matches!(e, Effect::AgentSend { text, .. } if text.contains("task_handoff")))
    }

    fn draft(m: &Model) -> String {
        m.talk_draft().map(|f| f.text().to_string()).unwrap_or_default()
    }

    fn key(m: &Model, key: &str) -> Option<Action> {
        m.mention_key(key, crate::keys::Mods::default())
    }

    #[test]
    fn an_at_in_the_composer_lists_the_model_menus_agents_and_takes_one() {
        let (mut m, _) = with_bob();
        typed(&mut m, "@b");
        let menu = m.mention_menu().expect("the dropdown");
        assert_eq!(menu.rows[0].name, "bob");
        assert!(menu.rows.iter().all(|row| !["dispatcher", "briefer"].contains(&row.name.as_str())));
        assert!(m.mention_colour("bob").is_some());
        assert_eq!(key(&m, "enter"), Some(Action::TalkMention { act: Mention::Take { index: 0 } }));
        m.update(Action::TalkMention { act: Mention::Take { index: 0 } });
        assert_eq!(draft(&m), "@bob ");
        assert!(m.mention_menu().is_none() && m.mention_holds(), "its ↵ held sends nothing");
        // Esc closes it for this tag; ↵ then sends. Deleted and typed again, it opens again.
        typed(&mut m, "x @a");
        assert!(m.mention_menu().is_some());
        m.update(Action::TalkMention { act: Mention::Close });
        assert!(m.mention_menu().is_none());
        assert_eq!(key(&m, "enter"), None);
        m.update(Action::FieldEdit { edit: Edit::Delete { to: Motion::Left } });
        m.update(Action::FieldEdit { edit: Edit::Delete { to: Motion::Left } });
        typed(&mut m, "@a");
        assert!(m.mention_menu().is_some(), "a new tag: open again");
    }

    #[test]
    fn a_row_taken_before_words_moves_past_them_and_a_spelled_tag_sends() {
        let (mut m, _) = with_bob();
        typed(&mut m, "@b fix it");
        for _ in 0.." fix it".len() {
            m.update(Action::FieldEdit { edit: Edit::Move { to: Motion::Left, select: false } });
        }
        m.update(Action::TalkMention { act: Mention::Take { index: 0 } });
        assert_eq!(draft(&m), "@bob fix it");
        assert!(m.mention_menu().is_none(), "the cursor is past the tag");
        // Spelled out: ↵ is the send's.
        m.update(Action::FieldEdit { edit: Edit::Move { to: Motion::End, select: false } });
        typed(&mut m, " @bob");
        assert!(m.mention_menu().is_some());
        assert_eq!(key(&m, "enter"), None);
    }

    #[test]
    fn no_dropdown_while_a_card_has_the_keys() {
        let (mut m, two) = with_bob();
        typed(&mut m, "@b");
        assert!(m.mention_menu().is_some());
        events(&mut m, &two, vec![Event::TurnStarted, crate::model::chat::tests::card(7, false)]);
        assert!(m.mention_menu().is_none());
        assert_eq!(key(&m, "enter"), None);
    }

    #[test]
    fn one_tag_hands_the_task_over_at_that_message() {
        let (mut m, two) = with_bob();
        let id = two.task().unwrap();
        typed(&mut m, "@Bob, fix the made-up tests");
        let sent = m.update(Action::TalkSend);
        assert_eq!(m.handing(id).map(|h| h.to.key.as_str()), Some("@bob"));
        assert!(asks(&sent), "{sent:?}");
        // Held for Bob, its leading tag dropped.
        assert_eq!(texts(&m, &two), ["fix the made-up tests"]);
        // Another agent while Bob's waits: refused, the draft kept.
        typed(&mut m, "@ana write the docs");
        let refused = m.update(Action::TalkSend);
        assert!(refused.iter().any(|e| matches!(e, Effect::Notice { text } if text == TAKEN)));
        assert_eq!(draft(&m), "@ana write the docs");
        assert_eq!(m.handing(id).map(|h| h.to.key.as_str()), Some("@bob"));
        // A client's ↵ hands nothing over.
        let (mut m, two) = with_bob();
        typed(&mut m, "@bob go");
        m.update(Action::TalkSend.sent_by(Origin::Socket));
        assert!(m.handing(two.task().unwrap()).is_none());
    }

    /// `@astra` in a Claude task: its row says the model, and ↵ hands the task to that model.
    #[test]
    fn an_alias_hands_the_task_to_the_model_it_stands_for() {
        let (mut m, two) = with_bob();
        typed(&mut m, "@astra");
        let row = m.mention_menu().expect("the dropdown").rows[0].clone();
        assert_eq!((row.name.as_str(), row.detail.as_str()), ("astra", "codex · gpt-6.3-astra"));
        typed(&mut m, " check it");
        m.update(Action::TalkSend);
        let to = m.handing(two.task().unwrap()).map(|h| h.to.key.clone());
        assert_eq!(to.as_deref(), Some("codex-gpt-6.3-astra"));
        assert_eq!(texts(&m, &two), ["check it"]);
    }

    /// `@fable` in a Claude task: offered as any alias, and ↵ switches the model, then sends.
    #[test]
    fn an_alias_of_its_own_runner_switches_the_model_in_place() {
        let (mut m, two) = with_bob();
        typed(&mut m, "@fab");
        let row = m.mention_menu().expect("the dropdown").rows[0].clone();
        assert_eq!(row.name, "fable");
        m.update(Action::TalkMention { act: Mention::Take { index: 0 } });
        assert_eq!(draft(&m), "@fable ");
        typed(&mut m, "check it");
        let effects = m.update(Action::TalkSend);
        let model = m.models.aliases().into_iter().find(|(name, ..)| name == "fable").expect("listed").2;
        let set = effects.iter().position(|e| matches!(e, Effect::AgentSetModel { model: to, .. } if *to == model));
        let sent = effects.iter().position(|e| matches!(e, Effect::AgentSend { .. }));
        assert!(set.is_some() && set < sent, "{effects:?}");
        assert!(m.handing(two.task().unwrap()).is_none());
        assert!(
            matches!(&effects[sent.unwrap()], Effect::AgentSend { text, .. } if text.contains("check it") && !text.contains("@fable"))
        );
    }

    /// Bob's Claude task, a turn running.
    fn mid_turn() -> (Model, Subject) {
        let (mut m, two) = with_bob();
        events(&mut m, &two, vec![Event::TurnStarted]);
        (m, two)
    }

    fn next_model(m: &Model, subject: &Subject) -> Option<String> {
        m.chat(subject).and_then(|chat| chat.model_next.clone())
    }

    #[test]
    fn an_alias_sent_now_mid_turn_waits_for_its_model() {
        let (mut m, two) = mid_turn();
        typed(&mut m, "@fable check it");
        let effects = m.update(Action::TalkSendNow);
        assert!(!effects.iter().any(|e| matches!(e, Effect::AgentSend { .. })), "{effects:?}");
        assert!(next_model(&m, &two).is_some_and(|id| id.contains("fable")));
        assert_eq!(texts(&m, &two), ["check it"]);
    }

    #[test]
    fn a_second_alias_never_takes_the_messages_of_the_first() {
        let (mut m, two) = mid_turn();
        typed(&mut m, "@fable review it");
        m.update(Action::TalkSend);
        let fable = next_model(&m, &two);
        typed(&mut m, "@fable and the docs");
        m.update(Action::TalkSend);
        typed(&mut m, "@opus test it");
        assert_eq!(m.update(Action::TalkSend), [Effect::Notice { text: NEXT_TAKEN.into() }]);
        assert_eq!((draft(&m).as_str(), next_model(&m, &two)), ("@opus test it", fable));
        assert_eq!(texts(&m, &two), ["review it", "and the docs"]);
    }

    #[test]
    fn an_alias_never_takes_back_a_handover_with_a_message() {
        let (mut m, two) = mid_turn();
        typed(&mut m, "@bob fix it");
        m.update(Action::TalkSend);
        typed(&mut m, "@fable and test it");
        assert_eq!(m.update(Action::TalkSend), [Effect::Notice { text: TAKEN.into() }]);
        assert_eq!(m.handing(two.task().unwrap()).map(|h| h.to.key.as_str()), Some("@bob"));
        assert_eq!((draft(&m).as_str(), next_model(&m, &two)), ("@fable and test it", None));
    }

    #[test]
    fn an_alias_whose_message_the_queue_refuses_changes_nothing() {
        let (mut m, two) = mid_turn();
        typed(&mut m, &"x".repeat(crate::model::chat::MAX_QUEUE - 3));
        m.update(Action::TalkSend);
        typed(&mut m, "@fable fix it");
        m.update(Action::TalkSend);
        assert_eq!((draft(&m).as_str(), next_model(&m, &two)), ("@fable fix it", None));
    }

    #[test]
    fn a_tags_message_the_queue_refuses_changes_nothing() {
        let (mut m, two) = with_bob();
        let id = two.task().unwrap();
        events(&mut m, &two, vec![Event::TurnStarted]);
        typed(&mut m, &"x".repeat(crate::model::chat::MAX_QUEUE - 3));
        m.update(Action::TalkSend);
        typed(&mut m, "@bob fix it");
        m.update(Action::TalkSend);
        assert_eq!(draft(&m), "@bob fix it");
        assert!(m.handing(id).is_none());
    }

    #[test]
    fn its_own_agents_tag_is_a_message_and_two_tags_are_said() {
        let (mut m, two) = with_bob();
        let id = two.task().unwrap();
        events(&mut m, &two, vec![Event::TurnStarted]);
        // A pick of Bob waits; its own agent's tag takes it back.
        m.update(Action::HandoffContinue { id, agent: Some("@bob".into()) });
        typed(&mut m, "@worker go on");
        m.update(Action::TalkSend);
        assert!(m.handing(id).is_none());
        assert_eq!(texts(&m, &two), ["@worker go on"]);
        events(&mut m, &two, vec![Event::TurnFinished { outcome: Outcome::Completed }, Event::TurnStarted]);
        // With `calls` off.
        m.features = m.features.clone().with(crate::features::Feature::Calls, false);
        typed(&mut m, "@bob and @ana, compare");
        m.update(Action::TalkSend);
        assert!(m.handing(id).is_none());
        assert_eq!(m.mention_hint(&two), Some(SEVERAL));
        // Typing again: said no more.
        typed(&mut m, "x");
        assert_eq!(m.mention_hint(&two), None);
    }
}
