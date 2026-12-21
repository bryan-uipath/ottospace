//! Tabs in panes (`pane_tabs`): a conversation is a pane's content, not the drawer's
//! (`docs/ai/pane-tabs.md`, "The model"). The drawer's state stays the one shown conversation:
//! "open" is "it has its pane".

use super::{Action, Axis, Effect, Kind, Model, Owner, Pane, PaneId};
use crate::agents::Start;
use crate::features::Feature;
use crate::runner::{RunnerId, Support};
use crate::talk::{Subject, Talk};
use crate::transcript::{Transcript, View};

impl Model {
    /// The pane of the tab on show holding `subject`'s conversation, kept behind or not.
    pub fn talk_pane(&self, subject: &Subject) -> Option<PaneId> {
        if !self.features.on(Feature::PaneTabs) {
            return None;
        }
        let holds = |id: &PaneId| matches!(self.pane(*id).map(|p| &p.kind), Some(Kind::Conversation { subject: s }) if s == subject);
        self.with_stacked(self.leaves_of(self.active)).into_iter().find(holds)
    }

    /// The conversation panes on show but the shown conversation's, in layout order: each draws its
    /// own conversation to read, until the user focuses it.
    pub fn talks_kept(&self) -> Vec<(PaneId, Subject)> {
        if !self.features.on(Feature::PaneTabs) {
            return Vec::new();
        }
        let shown = self.talk.as_ref().filter(|talk| talk.open).map(|talk| &talk.task);
        let kept = |id: PaneId| match self.pane(id).map(|p| &p.kind) {
            Some(Kind::Conversation { subject }) if Some(subject) != shown => Some((id, subject.clone())),
            _ => None,
        };
        self.shown_panes().into_iter().filter_map(kept).collect()
    }

    /// The kept conversations in Terminal view (`talks_kept`), each read from its session's file to
    /// show read-only (`kept_transcript`): its runner, session id and folder, for the shell's readers.
    /// Not one drawn natively (`live`) or watched with no agent here: its own transcript is its page's.
    pub fn talks_kept_read(&self) -> Vec<(Subject, RunnerId, String, String)> {
        let read = |subject: Subject| {
            let own = |chat: &super::chat::Chat| {
                chat.transcript.live || (chat.transcript.watched && !self.agent_runs(&subject))
            };
            if self.talk_view(&subject) != View::Terminal || self.chat(&subject).is_some_and(own) {
                return None;
            }
            let runner = self.runner_of(&subject).filter(|runner| runner.spec().attach.watch == Support::Yes)?;
            let (name, id) = self.session_of(&subject)?;
            // Where it started, as read; else the task's worktree or folder.
            let cwd = match self.facts(&name, &id).flatten() {
                Some(found) => found.cwd.clone(),
                None => {
                    let task = subject.task()?;
                    self.task_moved(task).map(String::from).or_else(|| self.tasks.get(task)?.dir().cloned())?
                }
            };
            Some((subject, runner, id, cwd))
        };
        self.talks_kept().into_iter().filter_map(|(_, subject)| read(subject)).collect()
    }

    /// A kept Terminal-view conversation's transcript, read from its session's file
    /// (`talks_kept_read`); else its own. None until its file is read.
    pub fn kept_transcript(&self, subject: &Subject) -> Option<&Transcript> {
        if !self.talks_kept_read().iter().any(|(kept, ..)| kept == subject) {
            return self.chat(subject).map(|chat| &chat.transcript);
        }
        let (runner, id) = self.session_of(subject)?;
        self.follows.get(&(runner, id))
    }

    /// After every step: the shown conversation, open, has a pane in the tab on show; with one
    /// there it is open, and with the keyboard its pane is focused. None there: it fills an empty
    /// pane on show (the focused first), else it is a new tab of the focused pane.
    pub(crate) fn settle_talk_pane(&mut self, effects: &mut Vec<Effect>) {
        if !self.features.on(Feature::PaneTabs) || *self.space() == Owner::Home {
            return;
        }
        // Decisions: the card's conversation splits beside the card (⌘L), never behind it.
        let card = self.decisions.as_ref().map(|run| run.pane).filter(|_| *self.space() == Owner::Decisions);
        if *self.space() == Owner::Decisions && card.is_none() {
            return;
        }
        // Before a gone task's pane empties: in Decisions it is the next card's (its task deleted).
        if card.is_some() {
            self.settle_card_talk(effects);
        }
        // A task gone: its conversation's pane is an empty place.
        for pane in &mut self.panes {
            if matches!(&pane.kind, Kind::Conversation { subject: Subject::Task(id) } if self.tasks.get(*id).is_none())
            {
                pane.kind = Kind::Empty;
            }
        }
        let Some(talk) = self.talk.clone() else { return };
        if let Some(id) = self.talk_pane(&talk.task) {
            // Collapsing it closes its pane (`talk_pane_collapse`): one on show is open.
            // The drawer's state follows, as `follow_space` keeps it: else the next step opens it (seed 703).
            if let Some(talk) = self.talk.as_mut() {
                (talk.open, self.drawer_open) = (true, true);
            }
            if talk.keys && self.focused != Some(id) {
                self.reveal(id, effects);
                self.focus_talk_pane(id, effects);
            }
            return;
        }
        // While a picture is annotated its pane keeps the show and the focus: the pane comes after (seed 50).
        if !talk.open || self.annotated().is_some() {
            return;
        }
        let kind = Kind::Conversation { subject: talk.task.clone() };
        let shown = self.layout.as_ref().map(|layout| layout.leaves()).unwrap_or_default();
        let at = self.focused.filter(|id| shown.contains(id));
        // An empty pane on show (a workbook's kept conversation comes back as one): the focused first.
        // Not one a mark's pane waits to fill (seed 1497).
        let empty = |id: &PaneId| {
            self.pane(*id).is_some_and(|p| p.kind == Kind::Empty)
                && !self.offer_waits(*id)
                && !self.marks.unfilled().iter().any(|waiting| waiting.pane == *id)
                && self.stack_of(*id).is_none()
        };
        let empty = at.filter(empty).or_else(|| shown.iter().copied().find(empty));
        let id = match (at, empty) {
            // `add`, not `open`: `open` leaves the conversation, taking back the keys ⌘L gave it.
            _ if let Some(card) = card => self.add(kind, Some(card), Axis::Right),
            // Its empty state gives way, as ⌘D's terminal fills it.
            (_, Some(at)) => {
                if let Some(pane) = self.panes.iter_mut().find(|pane| pane.id == at) {
                    pane.kind = kind;
                }
                at
            }
            (Some(at), None) => {
                self.next_id += 1;
                let id = self.next_id;
                self.panes.push(Pane { id, kind, cwd: None, fit: None, owned: false });
                // A live window stays on show: the conversation waits behind it.
                match self.live == Some(at) {
                    true => self.stack_behind(at, id),
                    false => self.stack_onto(at, id),
                }
                id
            }
            (None, None) => self.add(kind, None, Axis::Right),
        };
        // Its agent's first start, this step, or once its new worktree is made: a new task, which the
        // shell grows into its pane.
        let started =
            |e: &Effect| matches!(e, Effect::StartAgent { task, start: Start::New(_), .. } if *task == talk.task);
        let making = matches!(talk.task, Subject::Task(id) if self.making.iter().any(|m| m.task == id));
        let new_task = matches!(talk.task, Subject::Task(_)) && (making || effects.iter().any(started));
        // `city_beside_task`: its checkout's city on the right, at its first pane since it started or
        // its workspace was made.
        // Beside a Decisions card that pane has none, and its chance is spent.
        if let Subject::Task(task) = talk.task
            && let Some(due) = self.city_due.iter_mut().find(|(id, given)| *id == task && !given)
        {
            due.1 = true;
            if card.is_none() {
                self.city_beside(id, effects);
            }
        }
        // A live window keeps the focus (e.g. Back to app ending an annotation); in Decisions the card
        // keeps it unless the conversation was asked for the keys.
        match (self.live, card) {
            (Some(live), _) => self.focused = Some(live),
            // The card takes the focus back: visual mode off it ends, as for the conversation's (seed 224).
            (None, Some(card)) if !talk.keys => {
                // The card's place on show: a tab kept in front of it is focused, nothing moves.
                let card = self.shown_of(card);
                if self.visual != Some(card) {
                    self.leave_visual(effects);
                }
                self.focused = Some(card);
            }
            (None, _) => self.focus_talk_pane(id, effects),
        }
        // Visual mode is the focused terminal's: focus moved off it, it ends (seed 107).
        if self.visual.is_some_and(|pane| self.focused != Some(pane)) {
            self.leave_visual(effects);
        }
        if new_task {
            effects.push(Effect::TaskFill(id));
        }
        effects.push(Effect::Opened(id));
    }

    /// `city_beside_task`: a city pane right of new task conversation pane `id`, unless its tab
    /// shows one, a live window is on show, or there is no checkout to draw. The caller sets the focus after.
    fn city_beside(&mut self, id: PaneId, effects: &mut Vec<Effect>) {
        // Not while a live window is on show: the conversation waits behind it, and the city would split it.
        let shown = self.city_beside_task && self.live.is_none() && !self.city_pane_shown();
        if !shown || self.empty_folder(super::city::At::Pane(id)).is_none() {
            return;
        }
        let city = self.add(Kind::City, Some(id), Axis::Right);
        effects.extend([Effect::Opened(city), Effect::CityGlide(city)]);
    }

    /// Decisions: a conversation pane of a card no longer on show is the shown card's while its
    /// conversation is open (nothing moves), else it closes. The shown card's own stays, collapsed or not.
    fn settle_card_talk(&mut self, effects: &mut Vec<Effect>) {
        let talk = self.talk.clone().filter(|talk| talk.open);
        let card = self.decision_card().map(|(task, _)| Subject::Task(task));
        let of = |m: &Model, id: &PaneId| match m.pane(*id).map(|p| &p.kind) {
            Some(Kind::Conversation { subject }) => Some(subject.clone()),
            _ => None,
        };
        let mut stale: Vec<PaneId> = self
            .talk_panes_of(self.active)
            .into_iter()
            .filter(|id| of(self, id) != card)
            .filter(|id| talk.as_ref().is_none_or(|talk| of(self, id).as_ref() != Some(&talk.task)))
            .collect();
        // One stale pane becomes the shown card's; any others close, so it never has two.
        if let Some(talk) = talk.filter(|talk| self.talk_pane(&talk.task).is_none())
            && !stale.is_empty()
        {
            let first = stale.remove(0);
            if let Some(pane) = self.panes.iter_mut().find(|p| p.id == first) {
                pane.kind = Kind::Conversation { subject: talk.task };
            }
        }
        self.close_talk_panes(stale, effects);
    }

    /// `city_beside_task`: a task this step started (its agent, or its worktree asked for) is due
    /// its city once, at its conversation's first pane after: now, or when the user first opens it.
    pub(crate) fn note_city_due(&mut self, effects: &[Effect]) {
        if !self.city_beside_task {
            return;
        }
        for effect in effects {
            let task = match effect {
                Effect::StartAgent { task: Subject::Task(id), start: Start::New(_), .. } => Some(*id),
                Effect::AddWorktree { path, .. } => self.making.iter().find(|m| m.asked == *path).map(|m| m.task),
                _ => None,
            };
            // Its conversation already has a pane: its first pane came before the start, no city.
            if let Some(task) = task.filter(|task| !self.city_due.iter().any(|(id, _)| id == task)) {
                let shown = self.talk_pane(&Subject::Task(task)).is_some();
                self.city_due.push((task, shown));
            }
        }
    }

    /// The conversation panes of tab `at`, kept behind or not.
    pub(crate) fn talk_panes_of(&self, at: usize) -> Vec<PaneId> {
        let talk = |id: &PaneId| matches!(self.pane(*id).map(|p| &p.kind), Some(Kind::Conversation { .. }));
        self.with_stacked(self.leaves_of(at)).into_iter().filter(talk).collect()
    }

    /// Closes conversation panes as views only: the shown conversation stays as it was.
    pub(crate) fn close_talk_panes(&mut self, ids: Vec<PaneId>, effects: &mut Vec<Effect>) {
        let kept = self.talk.clone();
        for id in ids {
            self.close_pane(id, effects);
        }
        self.talk = kept;
    }

    /// Its pane takes the focus: visual mode (a terminal's, behind or beside it) ends.
    fn focus_talk_pane(&mut self, id: PaneId, effects: &mut Vec<Effect>) {
        self.leave_visual(effects);
        self.focused = Some(id);
    }

    /// A conversation's pane closed: the conversation is collapsed, its agent goes on. Its row,
    /// ⌘J or a needs-you click opens it again.
    pub(crate) fn talk_pane_closed(&mut self, kind: &Kind) {
        let Kind::Conversation { subject } = kind else { return };
        if let Some(talk) = self.talk.as_mut().filter(|talk| talk.task == *subject) {
            (talk.open, talk.keys) = (false, false);
        }
    }

    /// Whether `action` closes the shown conversation's pane: a pane close or a tab close.
    pub(super) fn closes_talk_pane(&self, action: &Action) -> bool {
        if !matches!(action, Action::Close { .. } | Action::CloseTab { .. }) {
            return false;
        }
        let Some(id) = self.talk.as_ref().and_then(|talk| self.talk_pane(&talk.task)) else { return false };
        match action {
            Action::Close { pane } => pane.or(self.focused) == Some(id),
            Action::CloseTab { index } => {
                self.tab_panes().get(index.unwrap_or(self.active)).is_some_and(|panes| panes.contains(&id))
            }
            _ => false,
        }
    }

    /// The user focused a conversation's pane: it is the one in front, the keyboard in it.
    pub(crate) fn talk_pane_focused(&mut self, id: PaneId, effects: &mut Vec<Effect>) {
        let Some(Kind::Conversation { subject }) = self.pane(id).map(|pane| pane.kind.clone()) else { return };
        if !self.by_user {
            return;
        }
        // Its conversation is the space's: in front, or a session looked at over it.
        match &subject {
            Subject::Task(task) => self.set_front(*task),
            Subject::Session { .. } if Owner::of(&subject) != *self.space() => {
                self.glance = Some((self.space().clone(), subject.clone()));
            }
            Subject::Session { .. } => {}
        }
        match self.talk.as_mut().filter(|talk| talk.task == subject) {
            Some(talk) => talk.open = true,
            None => self.talk = Some(Talk { task: subject, open: true, keys: false }),
        }
        self.talk_keys(true, effects);
    }

    /// The user's collapse of a conversation in its pane closes the pane. False: it has none.
    pub(crate) fn talk_pane_collapse(&mut self, effects: &mut Vec<Effect>) -> bool {
        let shown = self.talk.as_ref().filter(|talk| talk.open).and_then(|talk| self.talk_pane(&talk.task));
        let Some(id) = shown else { return false };
        self.close_pane(id, effects);
        true
    }

    /// `pane_tabs` turned off: conversations leave their panes for the drawer, as they were.
    pub(crate) fn talk_panes_off(&mut self, effects: &mut Vec<Effect>) {
        let held: Vec<PaneId> =
            self.panes.iter().filter(|p| matches!(p.kind, Kind::Conversation { .. })).map(|p| p.id).collect();
        self.close_talk_panes(held, effects);
    }
}
