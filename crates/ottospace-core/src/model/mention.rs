//! `@` in a running task's composer: a dropdown of the agents its model menu hands it to
//! (`talk_agents`), and on ↵ one tag hands the task over at that message (step 10's handover).
//! Two tags or more are a call of several agents (step 12, not built): sent as typed, said once.

use super::chat::Handover;
use super::{Effect, Menu, Model};
use crate::complete::{self, Candidate, Dropdown};
use crate::compose;
use crate::talk::Subject;

/// What the composer says once after a message that tagged two agents or more.
pub const SEVERAL: &str = "a call of several agents comes later: sent as typed to this one";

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

/// The word an agent is tagged by: `bob`, `worker`, `codex-gpt-6-astra`.
fn word(to: &Handover) -> &str {
    to.key.strip_prefix('@').unwrap_or(&to.key)
}

/// The agents `text` tags, in order, each once: `@bob, see @ana.` tags bob and ana. A word is a
/// tag only at a word's start and only if it names one of `agents`, whatever its case.
fn tagged<'a>(text: &str, agents: &'a [Handover]) -> Vec<&'a Handover> {
    let mut found: Vec<&Handover> = Vec::new();
    for raw in text.split_whitespace() {
        let Some(name) = raw.strip_prefix('@') else { continue };
        let name = name.trim_end_matches(compose::clause_end);
        let Some(to) = agents.iter().find(|to| word(to).eq_ignore_ascii_case(name)) else { continue };
        if !found.iter().any(|seen| seen.key == to.key) {
            found.push(to);
        }
    }
    found
}

impl Model {
    /// The `@` tag at the shown composer's cursor: where it starts and what is typed of it. Only
    /// in a task's own draft, nothing selected or being composed by an input method.
    fn mention_at(&self) -> Option<(usize, char, String)> {
        let chat = self.shown_draft_chat().filter(|chat| !chat.deny && !chat.answers_other())?;
        chat.subject.task()?;
        let field = &chat.draft;
        if !field.selection().is_empty() || field.marked().is_some() {
            return None;
        }
        let before = &field.text()[..field.cursor()];
        let (mark, typed) = compose::completing(before).filter(|(mark, _)| *mark == '@')?;
        Some((compose::completion(before, "").0.start, mark, typed))
    }

    /// The composer's `@` dropdown while its cursor is in a tag and Esc has not closed it: the
    /// agents of the model menu, the likelier first.
    pub fn mention_menu(&self) -> Option<Dropdown> {
        let key = self.mention_at()?;
        if self.mention.key.as_ref() == Some(&key) && self.mention.dismissed {
            return None;
        }
        let subject = self.shown_draft_chat()?.subject.clone();
        let candidates = self.talk_agents(&subject).into_iter().map(|to| {
            let name = word(&to).to_string();
            // The worker says what it runs; a saved agent its kind; a model its runner's name for it.
            let detail = match () {
                _ if to.key == super::personas::WORKER => format!("default · {}", to.tag),
                _ if to.name.eq_ignore_ascii_case(&name) => self.agent_kind(&to.tag),
                _ => to.name,
            };
            Candidate { name, kind: "agent", detail }
        });
        let (start, mark, typed) = key.clone();
        let rows = complete::rows(&typed, candidates.collect());
        if rows.is_empty() {
            return None;
        }
        let same = self.mention.key.as_ref().is_some_and(|(at, ..)| *at == start);
        let moved =
            self.mention.moved.as_ref().filter(|_| same).and_then(|name| rows.iter().position(|r| r.name == *name));
        let selected = complete::selected(moved, &typed, false, &rows);
        Some(Dropdown { mark, typed, start, rows, selected, note: None, stale: false })
    }

    /// A row's colour, as the model menu draws it: an agent's own (`theme::IDENTITY`), none for a model.
    pub fn mention_colour(&self, name: &str) -> Option<u8> {
        let subject = self.shown_draft_chat()?.subject.clone();
        self.talk_agents(&subject).into_iter().find(|to| word(to) == name).and_then(|to| to.colour)
    }

    /// The composer's keys while its dropdown shows: ↑ ↓ move, ↵ and ⇥ take, Esc closes.
    pub fn mention_key(&self, key: &str, mods: crate::keys::Mods) -> Option<crate::model::Action> {
        let menu = self.mention_menu()?;
        let bare = !mods.cmd && !mods.ctrl && !mods.alt && !mods.shift;
        let act = match key {
            "up" if bare => Mention::Move { delta: -1 },
            "down" if bare => Mention::Move { delta: 1 },
            "enter" | "tab" if bare => Mention::Take { index: menu.selected.unwrap_or(0) },
            "escape" => Mention::Close,
            _ => return None,
        };
        Some(crate::model::Action::TalkMention { act })
    }

    pub(super) fn mention_act(&mut self, act: Mention) {
        let Some(menu) = self.mention_menu() else { return };
        match act {
            Mention::Move { delta } => {
                let to = complete::moved(menu.selected, delta, menu.rows.len());
                let moved = to.and_then(|at| menu.rows.get(at)).map(|row| row.name.clone());
                self.mention = Menu { key: self.mention_at(), dismissed: false, moved };
            }
            Mention::Close => self.mention = Menu { key: self.mention_at(), dismissed: true, moved: None },
            Mention::Take { index } => {
                let Some(row) = menu.rows.get(index) else { return };
                let Some(chat) = self.shown_draft_chat_mut() else { return };
                let (word, text) = compose::completion_at(chat.draft.text(), chat.draft.cursor(), &row.name);
                if chat.draft.fits(word.clone(), &text) {
                    chat.draft.splice(word, &text);
                }
                self.mention = Menu::default();
            }
        }
    }

    /// The composer's hint after a message that tagged several agents, until the draft changes.
    pub fn mention_hint(&self, subject: &Subject) -> Option<&'static str> {
        (self.several.as_ref() == Some(subject)).then_some(SEVERAL)
    }

    /// ↵ or ⌘↵ in the shown composer, before it sends: one agent tagged (not the task's own) is
    /// picked to take the task at this message, the tag that leads it dropped; two or more say so.
    pub(super) fn mention_send(&mut self, effects: &mut Vec<Effect>) {
        let Some(chat) = self.shown_draft_chat().filter(|chat| !chat.deny && !chat.answers_other()) else { return };
        let (subject, text) = (chat.subject.clone(), chat.draft.text().to_string());
        let Some(id) = subject.task() else { return };
        let agents = self.talk_agents(&subject);
        let tags = tagged(&text, &agents);
        self.several = None;
        match tags.as_slice() {
            [to] if !self.handover_own(id, &to.key) => {
                let key = to.key.clone();
                // `@bob fix it`: Bob gets "fix it". A tag alone stays: the message must say something.
                let trimmed = text.trim_start();
                let lead = trimmed.split_whitespace().next().unwrap_or("");
                let rest = trimmed[lead.len()..].trim_start();
                let leads = lead
                    .strip_prefix('@')
                    .is_some_and(|name| name.trim_end_matches(compose::clause_end).eq_ignore_ascii_case(word(to)));
                if leads && !rest.is_empty() {
                    let rest = rest.to_string();
                    if let Some(chat) = self.shown_draft_chat_mut() {
                        chat.draft.splice(0..chat.draft.text().len(), &rest);
                    }
                }
                self.handoff_continue(id, Some(key), effects);
            }
            [_, _, ..] => self.several = Some(subject),
            _ => {}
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

    #[test]
    fn an_at_in_the_composer_lists_the_model_menus_agents_and_takes_one() {
        let (mut m, _) = with_bob();
        typed(&mut m, "@b");
        let menu = m.mention_menu().expect("the dropdown");
        assert_eq!(menu.rows[0].name, "bob");
        assert!(menu.rows.iter().all(|row| !["dispatcher", "briefer"].contains(&row.name.as_str())));
        assert!(m.mention_colour("bob").is_some());
        let enter = m.mention_key("enter", crate::keys::Mods::default());
        assert_eq!(enter, Some(Action::TalkMention { act: Mention::Take { index: 0 } }));
        m.update(Action::TalkMention { act: Mention::Take { index: 0 } });
        assert_eq!(m.talk_draft().map(|f| f.text().to_string()).as_deref(), Some("@bob "));
        assert!(m.mention_menu().is_none());
        // Esc closes it for this tag; ↵ then sends.
        typed(&mut m, "x @a");
        assert!(m.mention_menu().is_some());
        m.update(Action::TalkMention { act: Mention::Close });
        assert!(m.mention_menu().is_none());
        assert_eq!(m.mention_key("enter", crate::keys::Mods::default()), None);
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
    }

    #[test]
    fn its_own_agents_tag_is_a_message_and_two_tags_are_said() {
        let (mut m, two) = with_bob();
        let id = two.task().unwrap();
        events(&mut m, &two, vec![Event::TurnStarted]);
        typed(&mut m, "@worker go on");
        m.update(Action::TalkSend);
        assert!(m.handing(id).is_none());
        assert_eq!(texts(&m, &two), ["@worker go on"]);
        events(&mut m, &two, vec![Event::TurnFinished { outcome: Outcome::Completed }, Event::TurnStarted]);
        typed(&mut m, "@bob and @ana, compare");
        m.update(Action::TalkSend);
        assert!(m.handing(id).is_none());
        assert_eq!(m.mention_hint(&two), Some(SEVERAL));
        // Typing again: said no more.
        typed(&mut m, "x");
        assert_eq!(m.mention_hint(&two), None);
    }
}
