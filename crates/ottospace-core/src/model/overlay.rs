//! Overlay panels: the open sidebar and the open drawer float
//! over the panes instead of taking width from them. The panes are laid out as if both were
//! collapsed into their rails, so opening either moves and resizes nothing, hosted windows
//! included. Each is ephemeral: it closes after use.
//!
//! - The sidebar closes on its toggle (⌘⇧L, its rail cell, ←), Esc in its list, a click outside it,
//!   the keyboard leaving it, a move it made: a tab, a space or a pane chosen from it, or the
//!   empty pane under it filled (an explorer, a terminal), focus unmoved.
//! - The drawer folds on its toggle (⌘⇧R, →|, its rail item), a click outside it, or the keyboard
//!   leaving it for a pane. Esc in a conversation stays the agent's.
//! - The user's opening of the sidebar gives its list the keyboard; Esc or the toggle gives it back
//!   to the conversation it came from, else to the focused pane (it never left it).
//! - A client or a timer may open, switch or close either by asking (a section, the list, a
//!   draft); the shell logs each it opens. Its other steps open neither by the way.

use super::zones::Target;
use super::{Action, Effect, Envelope, Left, Mode, Model, Origin, Owner, PaneId, rail};

/// Why a client's pull of the drawer out over the panes, or back, is refused.
pub const WIDE_USERS: &str = "only the user pulls the drawer out or back";

/// How much of the panes a pulled-out drawer leaves showing at its left: it still reads as over them.
pub const PULLED_EDGE: f32 = 64.;

/// The pulled-out drawer's width, its rail included: the window less what lies left of the panes
/// (`left`) and `PULLED_EDGE` of them. Never narrower than `normal`, the drawer as it is otherwise.
pub fn pulled_width(window: f32, left: f32, normal: f32) -> f32 {
    (window - left - PULLED_EDGE).max(normal)
}

/// How long an overlay's slide in lasts, in milliseconds. Its close plays it backwards: drawn only,
/// the model has already closed it.
pub const SLIDE_MS: f32 = 140.;

/// How far in a slide of `ms` (an overlay's, `SLIDE_MS`; zoom-out's) is `at` milliseconds in: 0 out
/// of sight, 1 at rest. Eased out, so it is nearly there at once and never holds up a click.
pub fn slide(at: f32, ms: f32) -> f32 {
    crate::seal::ease_out((at / ms).clamp(0., 1.))
}

/// Where a slide of `ms` is `elapsed` milliseconds after it was `from` milliseconds in, moving in
/// (`opening`) or back out. A toggle mid-way turns it from where it is: 60 in, closed, 20 later is 40.
pub fn travel(from: f32, elapsed: f32, opening: bool, ms: f32) -> f32 {
    (if opening { from + elapsed } else { from - elapsed }).clamp(0., ms)
}

/// What an overlay rule compares a step with: the step's sender and action, and the view before it.
pub(super) struct Before {
    origin: Origin,
    action: Action,
    sidebar: bool,
    /// What is open from the left rail, a section or the transcript.
    on_left: Option<Left>,
    collapsed: bool,
    target: Target,
    /// The conversation had the keyboard, not the new-task box over it.
    talk: bool,
    view: (u32, Owner, Option<PaneId>),
    /// The focused pane was empty.
    empty: bool,
}

impl Model {
    /// The drawer is pulled out over the panes, an edge of them left showing: the user's choice,
    /// kept for every task (`layout.json`'s `drawer.wide`).
    pub fn talk_pulled(&self) -> bool {
        self.talk_wide
    }

    /// An action that asks for an overlay: what it opens stays open. A draft only a client's: a
    /// timer's waits behind the rail.
    pub(super) fn opens_overlay(action: &Action, origin: Origin) -> bool {
        match action {
            Action::ToggleSection { .. } | Action::FocusList => true,
            Action::OpenCompose { .. } => origin != Origin::System,
            _ => false,
        }
    }

    /// The focused pane is empty: ⌘T's tab, before what fills it.
    fn focused_empty(&self) -> bool {
        self.focused.and_then(|id| self.pane(id)).is_some_and(|p| p.kind == super::Kind::Empty)
    }

    /// The view an overlay rule compares the step with.
    pub(super) fn overlay_before(&self, sent: &Envelope) -> Before {
        let view = (self.tabs[self.active].id, self.space().clone(), self.focused);
        Before {
            origin: sent.origin,
            action: sent.action.clone(),
            sidebar: self.sidebar().is_some(),
            on_left: self.on_left,
            collapsed: self.drawer_collapsed(),
            target: self.focus_target(),
            talk: self.talk.as_ref().is_some_and(|talk| talk.keys) && self.keys_are_users(),
            view,
            empty: self.focused_empty(),
        }
    }

    /// A popup over everything (a row's menu, the palette, the picker, the quit question, the key
    /// reference): a click outside an overlay is its own, and dismisses neither.
    fn popped(&self) -> bool {
        let menu = self.row_menu.is_some() || self.agent.menu.is_some() || self.slot_dialog.is_some();
        let shown = self.keys || self.quick_look.is_some();
        menu || self.palette.is_some() || self.picker.is_some() || self.confirm.is_some() || shown
    }

    /// A click outside both overlays and both rails: each closes.
    pub(super) fn overlay_dismiss(&mut self, effects: &mut Vec<Effect>) {
        if self.popped() {
            return;
        }
        self.close_overlay_sidebar();
        self.fold_drawer(effects);
    }

    /// The drawer folds into its rail, whatever it shows (the inspector, the box's line put
    /// aside), but a capture's draft: the user's work in progress. What the toggle opens again is kept.
    pub(super) fn fold_drawer(&mut self, effects: &mut Vec<Effect>) {
        // Nor while the user's editor writes the open box's line (⌃G): its save would find no box.
        // Nor the box's own ✎ draft: its captures would be lost with a line put aside.
        if self.drawer_collapsed() || self.capture.is_some() || self.edits_compose() {
            return;
        }
        // Folded: no Esc in the sidebar hands the keyboard back to it.
        self.overlay_back = false;
        self.folded = Some(match () {
            // The drawer's own transcript: one over the left rail is a section's peer, not the drawer's.
            _ if self.listen.shown => rail::Folded::Transcript,
            _ if self.welcome() || self.compose.is_some() => rail::Folded::Box,
            _ => rail::Folded::Rest,
        });
        self.listen.shown = false;
        self.talk_keys(false, effects);
        if let Some(talk) = &mut self.talk {
            talk.open = false;
        }
        (self.inspector, self.drawer_open) = (None, false);
        if self.compose.is_some() {
            self.put_compose_aside();
        }
    }

    /// What is open from the left rail closes, a section or the transcript. Pinned, it stays open:
    /// only the keyboard leaves it.
    pub(super) fn close_overlay_sidebar(&mut self) {
        let left = matches!(self.focus_target(), Target::List(_) | Target::Rail(_) | Target::RailMore);
        if !self.sidebar_pinned {
            self.on_left = None;
        }
        if left {
            (self.list, self.rail_focus) = (None, None);
        }
    }

    /// Pinned, whether the action opens or closes the sidebar beside the panes, moving them. Pinned
    /// keeps it open, not what it shows: a section in another's place, or the transcript's, moves none.
    pub fn moves_docked(&self, action: &Action) -> bool {
        let open = self.on_left.is_some();
        self.sidebar_pinned
            && match action {
                Action::ToggleSection { section } => !open || self.sidebar() == Some(*section),
                Action::FocusList | Action::ListSection { .. } => !open,
                Action::CloseSidebar => self.sidebar().is_some(),
                _ => false,
            }
    }

    /// A restore of `layout.json` with the sidebar pinned: it opens again as the user left it.
    pub fn restores_pinned(&self, action: &Action) -> bool {
        self.sidebar_pinned && matches!(action, Action::RestoreLayout { .. })
    }

    /// After a step: what opened or closed an overlay by the rules above.
    pub(super) fn settle_overlays(&mut self, before: Before, effects: &mut Vec<Effect>) {
        // A client's or a timer's step opens neither by the way (a close that leaves the fresh start's
        // box): only one that asks (a section, the list, a draft; the first launch's Repos).
        // Pinned, it opens by the way neither: the panes would move. But a restore: the user's own.
        if before.origin != Origin::User && !Self::opens_overlay(&before.action, before.origin) {
            if !before.sidebar && self.sidebar().is_some() && !self.restores_pinned(&before.action) {
                self.close_overlay_sidebar();
                self.set_sidebar(None);
                // The transcript it took the place of is back (seed 1857).
                if before.on_left == Some(Left::Transcript) {
                    self.on_left = before.on_left;
                }
            }
            if before.collapsed && !self.drawer_collapsed() {
                self.fold_drawer(effects);
            }
        }
        if before.origin != Origin::User {
            return;
        }
        let left = |target: Target| matches!(target, Target::List(_) | Target::Rail(_) | Target::RailMore);
        let right = |target: Target| matches!(target, Target::Drawer | Target::Inspector | Target::DrawerRail(_));
        let target = self.focus_target();
        let own =
            matches!(before.action, Action::ToggleSection { .. } | Action::ListSection { .. } | Action::CloseSidebar);
        let free = matches!(self.mode(), Mode::Normal | Mode::Talk | Mode::List | Mode::Code);
        if !before.sidebar && self.sidebar().is_some() && free {
            // Opened by the user: its list takes the keyboard, from the conversation too. Not from
            // a box, a mode or an app that has it.
            // Not one behind the new-task box: Esc would open a closed one, or go to a pane not on show.
            self.overlay_back =
                before.target == Target::Drawer && before.talk && self.talk.as_ref().is_some_and(|talk| talk.open);
            self.talk_keys(false, effects);
            if self.list.is_none() {
                (self.list, self.rail_focus) = (Some(self.first_row()), None);
            }
        } else if before.on_left.is_some()
            && self.on_left.map(Left::section).map(|s| s.is_some()) == before.on_left.map(|l| l.section().is_some())
            && !own
        {
            // Open and still open, a section or the transcript (not one in the other's place): a move
            // away closes either.
            let view = (self.tabs[self.active].id, self.space().clone(), self.focused);
            let esc = matches!(before.action, Action::LeaveList) && left(before.target);
            // The drawer's own keys take the keyboard beside it: both may be open.
            let drawer = matches!(
                before.action,
                Action::TalkToggle | Action::TalkKeys { .. } | Action::RailSelect { .. } | Action::TalkCycle { .. }
            );
            let gone = left(before.target) && !left(target) && !drawer;
            // A row chosen in it that goes somewhere: a task's conversation, a repository, a workspace.
            let chose = matches!(
                before.action,
                Action::TaskTalk { .. }
                    | Action::TaskGo { .. }
                    | Action::TaskCard { .. }
                    | Action::SessionOpen { .. }
                    | Action::RepoClick { .. }
                    | Action::OpenRepo { .. }
                    | Action::ChangesOpen { .. }
            );
            // The empty pane under it filled: else it covers the new pane's left.
            let filled = before.empty && !self.focused_empty();
            if esc || gone || chose || filled || view != before.view {
                self.close_overlay_sidebar();
                if esc && std::mem::take(&mut self.overlay_back) {
                    self.keys_stay_users();
                    self.talk_keys(true, effects);
                }
            }
        } else if before.sidebar && self.sidebar().is_none() && own && left(before.target) {
            // Its toggle by key or click: the keyboard back where it came from.
            if std::mem::take(&mut self.overlay_back) {
                self.keys_stay_users();
                self.talk_keys(true, effects);
            }
        }
        if self.sidebar().is_none() && !left(self.focus_target()) {
            self.overlay_back = false;
        }
        // The keyboard left the drawer for a pane: it folds.
        let moves = matches!(
            before.action,
            Action::Focus { .. }
                | Action::FocusDir { .. }
                | Action::FocusCycle { .. }
                | Action::LeaveList
                | Action::Enter { .. }
                | Action::TalkKeys { on: false }
        );
        if !before.collapsed && moves && right(before.target) && matches!(self.focus_target(), Target::Pane(_)) {
            self.fold_drawer(effects);
        }
    }
}

#[cfg(test)]
mod pulled {
    use super::*;

    /// Pulled out, the drawer covers the panes but an edge; never narrower than it was; only as
    /// an overlay; only the user's; kept for every task.
    #[test]
    fn the_drawer_pulls_out_over_the_panes_leaving_an_edge_and_only_the_user_pulls_it() {
        assert_eq!(pulled_width(1400., 56., 420.), 1400. - 56. - PULLED_EDGE);
        assert_eq!(pulled_width(500., 56., 420.), 420., "a narrow window: as it was");
        let mut m = Model::default();
        assert_eq!(m.refusal(&Action::TalkWide, Origin::Socket), Some(WIDE_USERS));
        m.update(Action::TalkWide);
        assert!(m.talk_pulled());
        m.update(Action::TalkWide);
        assert!(!m.talk_pulled());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Axis;
    use crate::layout::Dir;
    use crate::model::{Kind, Section};

    /// Two terminals and a task with its conversation a tab (3) over the first; the keys on the second.
    fn workspace() -> Model {
        let mut m = Model::default();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Focus { pane: 1 });
        m.update(Action::OpenCompose { text: "one".into() });
        m.update(Action::ComposeWorktree { new: Some(false) });
        m.update(Action::ComposeSubmit { open: true });
        assert_eq!(m.talk_pane(&crate::talk::Subject::Task(1)), Some(3));
        m.update(Action::Focus { pane: 2 });
        assert_eq!(m.focus_target(), Target::Pane(2));
        m
    }

    #[test]
    fn the_slide_eases_out_to_rest() {
        let slide = |at| slide(at, SLIDE_MS);
        assert_eq!((slide(0.), slide(SLIDE_MS), slide(1e9), slide(-5.)), (0., 1., 1., 0.));
        assert!(slide(SLIDE_MS / 4.) > 0.5, "most of the way in the first quarter");
    }

    /// The close is the opening backwards, from where it is: a toggle mid-way turns it there.
    #[test]
    fn a_slide_travels_back_from_where_it_is() {
        let (slide, travel) =
            (|at| slide(at, SLIDE_MS), |from, elapsed, opening| travel(from, elapsed, opening, SLIDE_MS));
        assert_eq!((travel(0., 30., true), travel(SLIDE_MS, 30., false)), (30., SLIDE_MS - 30.));
        assert_eq!((travel(60., 20., false), travel(40., 1e9, true), travel(40., 1e9, false)), (40., SLIDE_MS, 0.));
        // As far out 30 ms into the close as 30 ms before the opening's end.
        assert_eq!(slide(travel(SLIDE_MS, 30., false)), slide(SLIDE_MS - 30.));
    }

    #[test]
    fn the_users_opening_gives_the_list_the_keyboard_and_esc_or_the_toggle_closes_it() {
        let mut m = workspace();
        for close in [Action::LeaveList, Action::ToggleSection { section: Section::Repos }, Action::CloseSidebar] {
            m.update(Action::ToggleSection { section: Section::Repos });
            assert_eq!((m.mode(), m.sidebar()), (Mode::List, Some(Section::Repos)), "{close:?}");
            // ↓ in the list and another section keep it open.
            m.update(Action::ListMove { delta: 1 });
            m.update(Action::ToggleSection { section: Section::Tasks });
            m.update(Action::ToggleSection { section: Section::Repos });
            assert_eq!(m.sidebar(), Some(Section::Repos), "{close:?}");
            m.update(close.clone());
            assert_eq!((m.sidebar(), m.focus_target()), (None, Target::Pane(2)), "{close:?}");
        }
    }

    /// Pinned, the sidebar stays open after a click outside, a move from it, Esc or a restore: only
    /// the keyboard leaves it. Its toggle still closes it. Only the user pins it.
    #[test]
    fn a_pinned_sidebar_stays_open_and_only_its_toggle_closes_it() {
        let mut m = workspace();
        assert_eq!(m.refusal(&Action::SidebarPin, Origin::Socket), Some(crate::sidebar::PIN_USERS));
        m.update(Action::SidebarPin);
        m.update(Action::NewTab);
        let outside = [
            Action::Focus { pane: 2 },
            Action::OverlayDismiss,
            Action::FocusDir { dir: Dir::Right },
            Action::LeaveList,
            Action::SelectTab { index: 0 },
            Action::TaskTalk { id: 1 },
        ];
        for step in outside {
            if m.sidebar().is_none() {
                m.update(Action::ToggleSection { section: Section::Tasks });
            }
            if m.mode() != Mode::List {
                m.update(Action::FocusList);
            }
            assert_eq!(m.mode(), Mode::List, "{step:?}");
            m.update(step.clone());
            assert_eq!((m.sidebar(), m.list), (Some(Section::Tasks), None), "{step:?}");
            assert_ne!(m.mode(), Mode::List, "{step:?}: the keyboard left it");
        }
        // Kept by a restart: it opens again, though a restore (no user's act) opens no overlay.
        let file = crate::layout_file::write(&m.layout_file(&[], &[], 0));
        let mut back = Model::default();
        let layout = Box::new(crate::layout_file::parse(&file).unwrap());
        back.update(
            Action::RestoreLayout { layout, gone: Vec::new(), home: None, launch: false }.sent_by(Origin::System),
        );
        assert_eq!((back.sidebar_pinned, back.sidebar()), (true, Some(Section::Tasks)));
        // A client's opening or closing of it is refused (the panes would move); its switch is not.
        let refused = |m: &Model, a: Action| m.refusal(&a, Origin::Socket);
        assert_eq!(refused(&m, Action::CloseSidebar), Some(crate::sidebar::DOCKED_USERS));
        assert_eq!(refused(&m, Action::ToggleSection { section: Section::Tasks }), Some(crate::sidebar::DOCKED_USERS));
        assert_eq!(refused(&m, Action::ToggleSection { section: Section::Repos }), None);
        // Its toggle closes it; unpinned, a click outside closes it again.
        m.update(Action::ToggleSection { section: Section::Tasks });
        assert_eq!(refused(&m, Action::FocusList), Some(crate::sidebar::DOCKED_USERS));
        assert_eq!(m.sidebar(), None);
        m.update(Action::ToggleSection { section: Section::Tasks });
        m.update(Action::CloseSidebar);
        assert_eq!(m.sidebar(), None);
        m.update(Action::SidebarPin);
        m.update(Action::ToggleSection { section: Section::Tasks });
        m.update(Action::OverlayDismiss);
        assert_eq!((m.sidebar_pinned, m.sidebar()), (false, None));
    }

    #[test]
    fn a_click_outside_or_a_move_from_it_closes_the_sidebar() {
        let mut m = workspace();
        let open = |m: &mut Model| {
            m.update(Action::ToggleSection { section: Section::Tasks });
            assert!(m.sidebar().is_some());
        };
        // A click on a pane, on what is outside both, or the keys back to the panes.
        for outside in [Action::Focus { pane: 2 }, Action::OverlayDismiss, Action::FocusDir { dir: Dir::Right }] {
            open(&mut m);
            m.update(outside.clone());
            assert!(m.sidebar().is_none() && m.list.is_none(), "{outside:?}");
        }
        // A tab or a task chosen from it: it closes, by click or by ↵.
        m.update(Action::NewTab);
        open(&mut m);
        m.update(Action::SelectTab { index: 0 });
        assert!(m.sidebar().is_none());
        open(&mut m);
        m.update(Action::TaskTalk { id: 1 });
        assert!(m.sidebar().is_none());
        open(&mut m);
        let row = m.list_rows().iter().position(|row| matches!(row, crate::list::ListRow::Task(1)));
        m.list = row;
        m.update(Action::ListChoose { axis: Axis::Right });
        assert!(m.sidebar().is_none() && row.is_some(), "{:?}", m.list_rows());
        // A menu over it: the click is the menu's.
        open(&mut m);
        m.update(Action::PaletteOpen);
        m.update(Action::OverlayDismiss);
        assert!(m.sidebar().is_some());
    }

    #[test]
    fn both_open_at_once_and_the_sidebar_gives_the_keyboard_back_to_the_conversation() {
        let mut m = workspace();
        m.update(Action::TalkKeys { on: true });
        assert_eq!(m.focus_target(), Target::Pane(3));
        m.update(Action::ToggleSection { section: Section::Repos });
        assert!(m.sidebar().is_some() && m.talk_pane(&crate::talk::Subject::Task(1)).is_some());
        assert_eq!(m.mode(), Mode::List);
        m.update(Action::LeaveList);
        assert_eq!((m.sidebar(), m.focus_target()), (None, Target::Pane(3)));
        // A click outside closes the sidebar; the conversation's pane stays.
        m.update(Action::ToggleSection { section: Section::Repos });
        m.update(Action::OverlayDismiss);
        assert!(m.sidebar().is_none() && m.talk_pane(&crate::talk::Subject::Task(1)).is_some());
    }

    /// `g` typed in a viewer, then the sidebar opened: its list has the keyboard, the count goes.
    #[test]
    fn a_viewers_count_goes_with_the_keyboard_to_the_sidebar() {
        let mut m = workspace();
        let at = None;
        m.update(Action::OpenFile {
            path: "/w/main.rs".into(),
            axis: Axis::Right,
            beside: None,
            reuse: false,
            at,
            owner: None,
            tab: false,
        });
        m.update(Action::ViewerKey { key: "g".into() });
        assert_eq!(m.viewer_pending().as_deref(), Some("g"));
        let pane = m.keyboard_viewer();
        m.update(Action::ToggleSection { section: Section::Machines });
        assert!(matches!(m.focus_target(), Target::List(_)));
        assert_eq!(pane.and_then(|id| m.viewer(id)).and_then(|v| v.pending.pending()), None);
    }

    /// Tabs in panes: no drawer, so a client's box, the editor's and the fresh start's are centred.
    #[test]
    fn with_tabs_in_panes_every_box_is_centred() {
        let features = crate::features::Features::all();
        let mut m = workspace();
        m.update(Action::SetFeatures { features: features.clone() });
        m.update(Action::OpenCompose { text: "theirs".into() }.sent_by(Origin::Socket));
        assert!(m.compose_centred());
        m.update(Action::EditorOpen);
        assert!(m.edits_compose() && m.compose_centred());
        // With the box in an empty place too: a client's and the editor's are centred, never at its foot.
        let mut m = workspace();
        m.update(Action::SetFeatures { features: crate::features::Features::all() });
        m.update(Action::WorkbookNew { uid: "00000000000000a1".into() });
        m.update(Action::ComposeEscape);
        m.update(Action::OpenCompose { text: "theirs".into() }.sent_by(Origin::Socket));
        assert!(m.empty_place().is_some() && m.compose_centred() && !m.compose_placed(), "{:?}", m.empty_place());
        let mut m = Model::default();
        m.update(Action::SetFeatures { features });
        assert!(m.welcome() && m.drawer_collapsed());
        m.update(Action::OpenCompose { text: String::new() });
        assert!(m.compose_centred());
    }

    /// A client's draft opens the box, centred: an agent offers a line for the user to file.
    #[test]
    fn a_clients_draft_opens_the_box() {
        let mut m = workspace();
        assert_eq!(m.refusal(&Action::OpenCompose { text: "theirs".into() }, Origin::Socket), None);
        m.update(Action::OpenCompose { text: "theirs".into() }.sent_by(Origin::Socket));
        assert!(m.compose_centred() && m.compose.is_some());
        assert!(m.sidebar().is_none());
    }

    #[test]
    fn a_clients_empty_draft_leaves_the_users_folded_line_kept() {
        let mut m = workspace();
        m.update(Action::OpenCompose { text: "mine".into() });
        m.update(Action::TalkToggle);
        assert!(m.drawer_collapsed());
        m.update(Action::OpenCompose { text: String::new() }.sent_by(Origin::Socket));
        assert!(m.compose_line().is_some_and(|l| l.is_empty()) && m.compose_kept.as_ref().is_some_and(|k| !k.theirs));
        let tasks = m.tasks.list.len();
        m.update(Action::ComposeSubmit { open: true }.sent_by(Origin::Socket));
        assert_eq!(m.tasks.list.len(), tasks, "a client filed the user's line");
    }

    /// A client opens, switches and closes the sidebar; so does the system's toggle.
    #[test]
    fn a_client_opens_switches_and_closes_the_sidebar() {
        for origin in [Origin::Socket, Origin::System] {
            let mut m = workspace();
            m.update(Action::TalkToggle);
            m.update(Action::ToggleSection { section: Section::Repos }.sent_by(origin));
            assert_eq!(m.sidebar(), Some(Section::Repos), "{origin:?}");
            m.update(Action::ToggleSection { section: Section::Tasks }.sent_by(origin));
            assert_eq!(m.sidebar(), Some(Section::Tasks), "{origin:?}");
            m.update(Action::CloseSidebar.sent_by(origin));
            assert!(m.sidebar().is_none(), "{origin:?}");
        }
        // A needs-you change of the task in front, or its agent's news: the user's drawer stays as left.
        let mut m = workspace();
        m.update(Action::TalkToggle);
        m.update(Action::TaskSetState { id: 1, state: crate::tasks::State::NeedsYou }.sent_by(Origin::System));
        assert!(m.drawer_collapsed());
    }

    /// A client opened the sidebar over an empty tab; the user's key fills that pane under it, focus
    /// unmoved: it closes, as for a move.
    #[test]
    fn filling_the_empty_pane_under_the_sidebar_closes_it() {
        let mut m = Model::default();
        // ⌘T as the shell sends it: a tab of one empty pane, focused.
        m.update(Action::NewEmptyTab);
        // The box at its foot put aside: a client's toggle waits behind it.
        m.update(Action::ComposeEscape);
        let empty = m.focused;
        assert!(m.focused_empty());
        m.update(Action::ToggleSection { section: Section::Repos }.sent_by(Origin::Socket));
        assert_eq!(m.sidebar(), Some(Section::Repos));
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        assert_eq!((m.focused, m.sidebar()), (empty, None));
    }
}
