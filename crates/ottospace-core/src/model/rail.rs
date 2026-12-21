//! The drawer's right rail (`docs/ai/spaces.md`, "The drawer's rail"): a narrow column at the
//! drawer's right edge, one item for each thing the drawer can show here, in two sections. On
//! top this workspace's tasks, the most urgent first; below a divider what is the same in every
//! workspace: the transcript, idle or recording. Always shown: with the drawer open, or the
//! drawer collapsed into it. The selected item is what the drawer shows; only the user changes it.

use serde::{Deserialize, Serialize};

use super::zones::Target;
use super::{Effect, Left, Model, Owner, Section};
use crate::tasks::{State, TaskId};

/// Why a client's choice on the rail is refused.
pub const RAIL_USERS: &str = "only the user switches what the drawer shows";
/// Why a client's ⌘⇧R, or its click on the drawer's →, is refused.
pub const DRAWER_USERS: &str = "only the user collapses or opens the drawer";

/// What the user's collapse folded away, for ⌘⇧R to bring back (`Model::folded`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folded {
    /// The transcript was shown.
    Transcript,
    /// The new-task box: the user's line, put aside, or a fresh start's (`Model::welcome`).
    Box,
    /// A conversation or the inspector.
    Rest,
}

/// What an item of the rail stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RailItem {
    /// The transcript: idle, or one on (running or paused).
    Transcript,
    Task {
        id: TaskId,
    },
}

/// The rail's two parts: this workspace's, then (below the divider) what every workspace shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RailSection {
    Workspace,
    Everywhere,
}

impl RailItem {
    pub fn section(self) -> RailSection {
        match self {
            RailItem::Task { .. } => RailSection::Workspace,
            RailItem::Transcript => RailSection::Everywhere,
        }
    }
}

impl Model {
    /// The rail's items, top to bottom: the selected space's tasks by urgency (needs you,
    /// running, later, on hold; done ones left out but the one in front), then the transcript
    /// while it can be had (`listen_item`).
    pub fn rail(&self) -> Vec<RailItem> {
        self.rail_of(self.space())
    }

    /// The rail of space `of`: none. Tasks are panes, the transcript is at the left rail's foot
    /// (`transcript_left`).
    pub fn rail_of(&self, _of: &Owner) -> Vec<RailItem> {
        Vec::new()
    }

    /// What the rail holds, drawn or not: ⌘⇧R and ⌘⌥] / ⌘⌥[ pick from it.
    fn rail_items_of(&self, of: &Owner) -> Vec<RailItem> {
        let front = self.front(of);
        let done = |id: &TaskId| self.tasks.get(*id).is_some_and(|task| task.state == State::Done);
        let shown = |id: &TaskId| (Some(*id) == front || !done(id)) && !self.put_away(*id);
        let tasks = self.space_tasks(of).into_iter().filter(shown);
        let transcript = self.listen_item().then_some(RailItem::Transcript);
        tasks.map(|id| RailItem::Task { id }).chain(transcript).collect()
    }

    /// The item the drawer shows, while there is a rail: the transcript while it is shown there, else
    /// the task in front. One over the left rail is not the drawer's.
    pub fn rail_selected(&self) -> Option<RailItem> {
        let rail = self.rail_items_of(self.space());
        let shown = match self.listen.shown {
            true => Some(RailItem::Transcript),
            false => self.front(self.space()).map(|id| RailItem::Task { id }),
        };
        shown.filter(|item| rail.contains(item))
    }

    /// The drawer is collapsed into its rail: nothing is in its place, neither the transcript, a
    /// conversation, the new-task box, a capture's draft nor the inspector.
    pub fn drawer_collapsed(&self) -> bool {
        // A conversation in its pane, the transcript over the left rail: not in the drawer.
        let talk = self.talk.as_ref().is_some_and(|talk| talk.open && self.talk_pane(&talk.task).is_none());
        let listen = self.listen.shown;
        let boxed = self.compose.is_some() || self.welcome_shown();
        // The inspector in its pane: not in the drawer.
        let elsewhere = self.bar_draft().is_some();
        !(listen || talk || boxed || elsewhere)
    }

    /// The section open from the left rail, if one is: not the transcript.
    pub fn sidebar(&self) -> Option<Section> {
        self.on_left.and_then(Left::section)
    }

    /// Opens `section` from the left rail, in the transcript's place; `None` closes the open
    /// section, never the transcript.
    pub(crate) fn set_sidebar(&mut self, section: Option<Section>) {
        match section {
            Some(section) => self.on_left = Some(Left::Section(section)),
            None if self.sidebar().is_some() => self.on_left = None,
            None => {}
        }
    }

    /// The transcript is shown over the panes from the left rail, as a section is.
    pub fn transcript_left(&self) -> bool {
        self.on_left == Some(Left::Transcript)
    }

    /// The transcript is shown: from the left rail with tabs in panes, else in the drawer.
    pub fn listen_shown(&self) -> bool {
        self.transcript_left() || self.listen.shown
    }

    /// Shows or hides the transcript on the left rail, in an open section's place (its list lets
    /// the keyboard go).
    pub(crate) fn show_listen(&mut self, on: bool) {
        if on {
            if self.sidebar().is_some()
                && matches!(self.focus_target(), Target::List(_) | Target::Rail(_) | Target::RailMore)
            {
                (self.list, self.rail_focus) = (None, None);
            }
            self.on_left = Some(Left::Transcript);
        } else if self.transcript_left() {
            self.on_left = None;
        }
    }

    /// The selected item while the drawer's place shows it: not while collapsed, nor while the
    /// inspector, a capture's draft or the new-task box is there. What the rail lifts.
    pub fn rail_shown(&self) -> Option<RailItem> {
        let taken = self.inspector.is_some() || self.bar_draft().is_some();
        let boxed = self.compose.is_some() || self.welcome_shown();
        let talk = self.talk.as_ref().is_some_and(|talk| talk.open);
        self.rail_selected().filter(|item| match item {
            RailItem::Transcript => self.listen.shown && !taken,
            RailItem::Task { .. } => !self.listen.shown && !taken && !boxed && talk,
        })
    }

    /// Collapsed, with something the user's ⌘⇧R would open: the conversation, else the transcript.
    pub fn drawer_opens(&self) -> bool {
        let boxed = self.folded == Some(Folded::Box);
        self.drawer_collapsed() && (self.talk.is_some() || self.listen_item() || boxed)
    }

    /// The fresh start's new-task box is in the drawer: never, there is no drawer.
    pub fn welcome_shown(&self) -> bool {
        false
    }

    /// The user's choice of an item: the drawer shows it, open. The transcript is shown here,
    /// in this space's drawer (its source pane's tab is not brought up); a task is put in front.
    /// The inspector closes and the new-task box's line is kept: they were in its place. A
    /// capture's draft stays until kept or discarded. An item not on the rail: nothing.
    pub(super) fn rail_select(&mut self, item: RailItem, effects: &mut Vec<Effect>) {
        if !self.rail_items_of(self.space()).contains(&item) {
            return;
        }
        if self.compose_host() == Some(super::Host::Drawer) {
            self.put_compose_aside();
        }
        match item {
            RailItem::Transcript => {
                // The conversation gives the keyboard back, or the transcript would be taken from under it.
                self.talk_keys(false, effects);
                self.show_listen(true);
            }
            RailItem::Task { id } => {
                // The drawer's transcript gives way; one over the left rail stays, as a section does.
                self.listen.shown = false;
                self.set_front(id);
                if let Some(talk) = &mut self.talk {
                    talk.open = true;
                }
            }
        }
    }

    /// The next (positive) or previous item of the rail, from the one selected. It wraps. None
    /// selected (a session's space: no task in front): from the top, or the foot.
    pub(super) fn rail_cycle(&mut self, delta: i32, effects: &mut Vec<Effect>) {
        let rail = self.rail_items_of(self.space());
        let from = match self.rail_selected().and_then(|item| rail.iter().position(|it| *it == item)) {
            Some(at) => at as i64,
            // Just above the top, or on it: a step lands on the first, or wraps to the last.
            None if !rail.is_empty() => {
                if delta > 0 {
                    -1
                } else {
                    0
                }
            }
            None => return,
        };
        let to = (from + i64::from(delta)).rem_euclid(rail.len() as i64) as usize;
        self.rail_select(rail[to], effects);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Axis;
    use crate::features::Features;
    use crate::model::{Action, Kind, Origin, Section};

    fn task(id: TaskId) -> RailItem {
        RailItem::Task { id }
    }

    #[test]
    fn with_tabs_in_panes_no_right_rail_and_the_transcript_and_a_section_take_turns_over_the_left() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: Features::all() });
        m.update(Action::OpenCompose { text: "one".into() });
        m.update(Action::ComposeSubmit { open: true });
        m.update(Action::ListenFixture.sent_by(Origin::System));
        assert_eq!(m.rail(), vec![]);
        m.update(Action::ListenShow { on: true });
        assert!(m.transcript_left() && m.sidebar().is_none());
        m.update(Action::ToggleSection { section: Section::Tasks });
        assert_eq!((m.sidebar(), m.listen_shown()), (Some(Section::Tasks), false));
        m.update(Action::ListenShow { on: true });
        assert_eq!((m.sidebar(), m.listen_shown()), (None, true));
        m.update(Action::OverlayDismiss);
        assert!(!m.listen_shown());
        // Pinned, still one at a time.
        m.update(Action::SidebarPin);
        m.update(Action::ToggleSection { section: Section::Tasks });
        m.update(Action::ListenShow { on: true });
        assert_eq!((m.sidebar(), m.listen_shown(), m.sidebar_pinned), (None, true, true));
        // Pinned, a click outside leaves the transcript open, as a section.
        m.update(Action::OverlayDismiss);
        assert!(m.transcript_left());
        // A client's section takes the pinned transcript's place, as another section's: it stays open.
        m.update(Action::ToggleSection { section: Section::Tasks }.sent_by(Origin::Socket));
        assert_eq!((m.sidebar(), m.transcript_left()), (Some(Section::Tasks), false));
        m.update(Action::ListenShow { on: true });
        // As a section: the new-task box leaves it, and the drawer's toggle folds the box alone; again,
        // the box is back.
        m.update(Action::OpenCompose { text: "draft".into() });
        assert!(m.transcript_left() && !m.drawer_collapsed());
        m.update(Action::TalkToggle);
        assert_eq!((m.transcript_left(), m.folded), (true, Some(Folded::Box)));
        m.update(Action::TalkToggle);
        assert!(m.transcript_left() && m.compose.is_some());
        m.update(Action::CloseCompose);
        // Nor does a client's box close it: the panes would move.
        m.update(Action::OpenCompose { text: "two".into() }.sent_by(Origin::Socket));
        assert!(m.transcript_left());
        m.update(Action::CloseCompose);
        m.update(Action::ToggleSection { section: Section::Tasks });
        assert_eq!((m.sidebar(), m.listen_shown()), (Some(Section::Tasks), false));
        m.update(Action::SidebarPin);
        m.update(Action::CloseSidebar);
        // ⌘⇧R and ⌘⌥] keep their meaning without the rail drawn: the transcript, the next task.
        m.talk = None;
        m.update(Action::TalkToggle);
        assert!(m.transcript_left());
        m.update(Action::TalkCycle { delta: 1 });
        // The next task is the drawer's: the transcript stays, as a section would.
        assert_eq!((m.listen_shown(), m.rail_selected()), (true, Some(task(1))));
    }

    /// Over the left rail the transcript is a section's peer: the user's new-task box leaves it
    /// floating, as it leaves a section; a click outside closes either.
    #[test]
    fn with_tabs_in_panes_the_new_task_box_leaves_the_transcript_as_a_section() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: Features::all() });
        m.update(Action::ListenFixture.sent_by(Origin::System));
        for left in [None, Some(Section::Tasks)] {
            match left {
                None => m.update(Action::ListenShow { on: true }),
                Some(section) => m.update(Action::ToggleSection { section }),
            };
            m.update(Action::OpenCompose { text: "draft".into() });
            assert_eq!((m.sidebar(), m.transcript_left()), (left, left.is_none()));
            m.update(Action::CloseCompose);
            m.update(Action::OverlayDismiss);
            assert!(m.on_left.is_none());
        }
    }

    /// The owner: "the transcript is still one click away". With no task, the user's ⌘⇧R shows
    /// the transcript idle over the left rail; a client's does not.
    #[test]
    fn with_no_task_the_users_toggle_opens_the_idle_transcript() {
        let mut m = Model::default();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::ListenFixture.sent_by(Origin::System));
        m.update(Action::TalkToggle.sent_by(Origin::Socket));
        assert!(!m.listen_shown());
        m.update(Action::TalkToggle);
        assert!(m.transcript_left() && m.listen.on.is_none());
        // Nothing could be heard: nothing opens.
        let mut m = Model::default();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::TalkToggle);
        assert!(!m.listen_shown());
    }

    /// ⌘⇧L opens the sidebar on the section open last; ← and ⌘⇧L close it.
    #[test]
    fn the_sidebar_toggle_opens_the_section_open_last() {
        let mut m = Model::default();
        assert_eq!((m.sidebar(), m.sidebar_toggled()), (None, Section::Repos));
        m.update(Action::ToggleSection { section: Section::Tasks });
        assert_eq!(m.sidebar_toggled(), Section::Tasks);
        m.update(Action::ToggleSection { section: m.sidebar_toggled() });
        assert_eq!((m.sidebar(), m.sidebar_toggled()), (None, Section::Tasks));
        m.update(Action::ToggleSection { section: m.sidebar_toggled() });
        assert_eq!(m.sidebar(), Some(Section::Tasks));
        m.update(Action::CloseSidebar);
        assert_eq!(m.sidebar_toggled(), Section::Tasks);
        // A section no longer on the rail: its first.
        m.update(Action::SetRoutines { dir: Some("/r".into()), listed: Vec::new(), broken: Vec::new() });
        m.update(Action::ToggleSection { section: Section::Routines });
        m.update(Action::CloseSidebar);
        m.update(Action::SetRoutines { dir: None, listed: Vec::new(), broken: Vec::new() });
        assert_eq!(m.sidebar_toggled(), Section::Repos);
    }
}
