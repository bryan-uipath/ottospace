//! Tabs in panes (`pane_tabs`): a conversation is a pane's content, not the drawer's
//! (`docs/ai/pane-tabs.md`, "The model"). The drawer's state stays the one shown conversation:
//! "open" is "it has its pane".

use super::{Axis, Effect, Kind, Model, Owner, Pane, PaneId};
use crate::features::Feature;
use crate::talk::{Subject, Talk};

impl Model {
    /// The pane of the tab on show holding `subject`'s conversation, kept behind or not.
    pub(crate) fn talk_pane(&self, subject: &Subject) -> Option<PaneId> {
        let panes = self.tab_panes().get(self.active).cloned().unwrap_or_default();
        let holds = |id: &PaneId| matches!(self.pane(*id).map(|p| &p.kind), Some(Kind::Conversation { subject: s }) if s == subject);
        panes.into_iter().find(holds)
    }

    /// After every step: the shown conversation, open, has a pane in the tab on show. None there:
    /// it fills an empty tab or a lone empty pane, else it is a new tab of the focused pane.
    /// True if it made one.
    pub(crate) fn settle_talk_pane(&mut self, effects: &mut Vec<Effect>) -> bool {
        if !self.features.on(Feature::PaneTabs) || matches!(self.space(), Owner::Home | Owner::Decisions) {
            return false;
        }
        let Some(talk) = self.talk.clone().filter(|talk| talk.open) else { return false };
        if self.talk_pane(&talk.task).is_some() {
            return false;
        }
        let kind = Kind::Conversation { subject: talk.task };
        let shown = self.layout.as_ref().map(|layout| layout.leaves()).unwrap_or_default();
        let at = self.focused.filter(|id| shown.contains(id));
        let id = match at {
            // An empty pane alone: its empty state gives way, as ⌘D's terminal fills it.
            Some(at) if self.lone_empty(at) => {
                if let Some(pane) = self.panes.iter_mut().find(|pane| pane.id == at) {
                    pane.kind = kind;
                }
                at
            }
            Some(at) => {
                self.next_id += 1;
                let id = self.next_id;
                self.panes.push(Pane { id, kind, cwd: None, fit: None, owned: false });
                self.stack_onto(at, id);
                id
            }
            None => self.add(kind, None, Axis::Right),
        };
        self.focused = Some(id);
        effects.push(Effect::Opened(id));
        true
    }

    /// A conversation's pane closed: the conversation is collapsed, its agent goes on. Its row,
    /// ⌘J or a needs-you click opens it again.
    pub(crate) fn talk_pane_closed(&mut self, kind: &Kind) {
        let Kind::Conversation { subject } = kind else { return };
        if let Some(talk) = self.talk.as_mut().filter(|talk| talk.task == *subject) {
            (talk.open, talk.keys) = (false, false);
        }
    }

    /// The user focused a conversation's pane: it is the one in front, the keyboard in it.
    pub(crate) fn talk_pane_focused(&mut self, id: PaneId, effects: &mut Vec<Effect>) {
        let Some(Kind::Conversation { subject }) = self.pane(id).map(|pane| pane.kind.clone()) else { return };
        if !self.by_user {
            return;
        }
        if let Some(task) = subject.task() {
            self.set_front(task);
        }
        if self.talk.as_ref().is_none_or(|talk| talk.task != subject) {
            self.talk = Some(Talk { task: subject, open: true, keys: false });
        }
        self.talk_keys(true, effects);
    }
}
