//! Directional focus across the window's zones: left of the panes the section list, then the
//! left rail; right of them the drawer, then the drawer's rail (`rail`). The user's alone: a client's focus move stops at the
//! panes, as before.

use serde::Serialize;

use super::rail::RailItem;
use super::{Action, Effect, Kind, Model, Section};
use crate::layout::{Dir, Node};
use crate::model::PaneId;

/// The left rail's sections, top to bottom, as the shell draws them; the tools (`Section::tool`)
/// last, in its foot. Calendar only while a feed is set, and Skills, `config.ts`'s, before it: `Model::sections`.
pub const SECTIONS: [Section; 12] = [
    Section::Repos,
    Section::Projects,
    Section::Tasks,
    Section::Agents,
    Section::Routines,
    Section::Factories,
    Section::Apps,
    Section::Calendar,
    Section::Marks,
    Section::Changes,
    Section::History,
    Section::Machines,
];

/// The fewest cells the left rail's scrolling sections keep before its tools fold (`rail_folded`).
pub const TOP_CELLS: usize = 2;

/// A rail when it has the keyboard, in list mode as the section list does: a section's cell, the
/// left rail's … (its tools folded), or an item of the drawer's rail.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RailFocus {
    Left(Section),
    More,
    Right(RailItem),
}

/// Where the keyboard is, for the state reply and the property test.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Pane(PaneId),
    /// The open section's list, on this row.
    List(usize),
    Rail(Section),
    /// The left rail's …, its tools folded.
    RailMore,
    /// An item of the drawer's rail.
    DrawerRail(RailItem),
    /// The drawer: the agent's terminal or the new task.
    Drawer,
    /// The accessibility inspector in the drawer's place: its rows.
    Inspector,
    /// No pane, and nothing else has it.
    Nothing,
}

/// The row a section's list was left on, however it was left: where ⌘⌥← comes back to. Not
/// part of what the model shows, so its `Debug` says nothing of it.
#[derive(Clone, Copy, Default)]
pub struct KeptRow(pub Option<(Section, usize)>);

impl std::fmt::Debug for KeptRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeptRow")
    }
}

/// Why a client's key on a rail does nothing.
pub const RAILS_USERS: &str = "only the user moves the keyboard over the rails";

impl Model {
    /// Where the keyboard is.
    pub fn focus_target(&self) -> Target {
        match self.rail_focus {
            Some(RailFocus::Left(section)) => Target::Rail(section),
            Some(RailFocus::More) => Target::RailMore,
            Some(RailFocus::Right(item)) => Target::DrawerRail(item),
            None if self.list.is_some() => Target::List(self.list.unwrap_or_default()),
            // The inspector in its pane is that pane's, as a conversation's below.
            None if self.inspector.as_ref().is_some_and(|inspector| inspector.filtering) => {
                match self.panes.iter().find(|p| matches!(p.kind, Kind::Inspector { .. })) {
                    Some(pane) => Target::Pane(pane.id),
                    None => Target::Inspector,
                }
            }
            // A conversation in its pane is that pane's: its neighbours lie by the layout.
            None if let Some(id) =
                self.talk.as_ref().filter(|talk| talk.keys).and_then(|talk| self.talk_pane(&talk.task)) =>
            {
                Target::Pane(id)
            }
            None if self.talk.as_ref().is_some_and(|talk| talk.keys) || self.compose_keys() => Target::Drawer,
            None => self.focused.map_or(Target::Nothing, Target::Pane),
        }
    }

    /// A user's move that crosses zones, or one over a rail. True: it was handled here.
    pub(super) fn zones(&mut self, action: &Action, effects: &mut Vec<Effect>) -> bool {
        match (action, self.rail_focus) {
            (Action::FocusDir { dir }, Some(RailFocus::Left(section))) => match dir {
                Dir::Up | Dir::Down => self.rail_move(if *dir == Dir::Up { -1 } else { 1 }),
                Dir::Right => self.open_section(section, effects),
                Dir::Left => {}
            },
            // The drawer's rail: ↑ ↓ move, ← back to the panes; nothing lies right of it.
            (Action::FocusDir { dir }, Some(RailFocus::Right(_))) => match dir {
                Dir::Up | Dir::Down => self.rail_move(if *dir == Dir::Up { -1 } else { 1 }),
                Dir::Left => self.back_to_pane(Dir::Right, effects),
                Dir::Right => {}
            },
            (Action::ListMove { delta }, Some(_)) => self.rail_move(*delta),
            (Action::ListChoose { .. }, Some(RailFocus::Left(section))) => self.open_section(section, effects),
            // The …: ↑ ↓ move, ← nothing; → and ↵ open its menu, which the shell does: it knows where the … is.
            (Action::FocusDir { dir }, Some(RailFocus::More)) => match dir {
                Dir::Up | Dir::Down => self.rail_move(if *dir == Dir::Up { -1 } else { 1 }),
                Dir::Left | Dir::Right => {}
            },
            (Action::ListChoose { .. }, Some(RailFocus::More)) => {}
            // ↵ shows the item; the keys stay on the rail.
            (Action::ListChoose { .. }, Some(RailFocus::Right(item))) => self.rail_select(item, effects),
            (Action::LeaveList, Some(RailFocus::Left(_) | RailFocus::More)) => self.back_to_pane(Dir::Left, effects),
            (Action::LeaveList, Some(RailFocus::Right(_))) => self.back_to_pane(Dir::Right, effects),
            // Other list keys (Tab, s, h, x) do nothing on a rail.
            (Action::ListSection { .. } | Action::ListSnooze { .. } | Action::ListHold, Some(_)) => {}
            (Action::ListDismiss | Action::ListUndo | Action::ListReorder { .. }, Some(_)) => {}
            (Action::FocusDir { dir: Dir::Left }, None) if self.list.is_some() => {
                self.list = None;
                self.rail_focus = self.sidebar().map(|section| self.rail_stop(section));
            }
            (Action::FocusDir { dir: Dir::Right }, None) if self.list.is_some() => {
                self.back_to_pane(Dir::Left, effects)
            }
            // Right of the drawer its rail, while it shows; else the drawer is the last zone.
            (Action::FocusDir { dir: Dir::Right }, None) if self.in_right_zone() => self.enter_drawer_rail(effects),
            (Action::FocusDir { dir: Dir::Left }, None) if self.in_right_zone() => {
                self.leave_right_zone(effects);
                self.back_to_pane(Dir::Right, effects);
            }
            // Zen hides the zones beside the panes.
            (Action::FocusDir { dir }, None) if self.zen.is_some() && self.at_edge(*dir) => {}
            // A pane at the edge: on into the zone beside it.
            (Action::FocusDir { dir: dir @ (Dir::Left | Dir::Right) }, None) if self.at_edge(*dir) => {
                if *dir == Dir::Left {
                    match self.sidebar() {
                        Some(section) => self.open_section(section, effects),
                        None => self.rail_focus = Some(RailFocus::Left(self.sections()[0])),
                    }
                } else if !self.listen.shown
                    && self.talk.as_ref().is_some_and(|talk| talk.open && self.agent_runs(&talk.task))
                {
                    self.talk_keys(true, effects);
                } else {
                    // The transcript, or a stopped agent's conversation, takes no keys: on to the rail, if drawn.
                    self.enter_drawer_rail(effects);
                }
            }
            _ => return false,
        }
        true
    }

    /// No pane lies that way from the focused one (or there is none).
    fn at_edge(&self, dir: Dir) -> bool {
        match (self.focused, &self.layout) {
            (Some(from), Some(layout)) => layout.neighbor(from, dir).is_none(),
            _ => true,
        }
    }

    /// The keyboard is in what the drawer's place shows: the conversation, the new task, or the inspector.
    pub(super) fn in_right_zone(&self) -> bool {
        matches!(self.focus_target(), Target::Drawer | Target::Inspector)
    }

    /// The drawer's place gives up the keyboard: a new task's line is put aside.
    fn leave_right_zone(&mut self, effects: &mut Vec<Effect>) {
        self.talk_keys(false, effects);
        self.compose_aside();
        if let Some(inspector) = &mut self.inspector {
            inspector.filtering = false;
        }
    }

    /// The new task being typed in the drawer gives up the keyboard: its line is kept for the
    /// box's next opening.
    fn compose_aside(&mut self) {
        if self.compose_keys() {
            self.put_compose_aside();
        }
    }

    /// Up (negative) or down the rail, wrapping.
    fn rail_move(&mut self, delta: i32) {
        let step = |at: usize, len: usize| (at as i64 + i64::from(delta)).rem_euclid(len as i64) as usize;
        self.rail_focus = match self.rail_focus {
            Some(left @ (RailFocus::Left(_) | RailFocus::More)) => {
                let stops = self.rail_stops();
                let at = stops.iter().position(|stop| *stop == left).unwrap_or(0);
                Some(stops[step(at, stops.len())])
            }
            Some(RailFocus::Right(item)) => {
                let items = self.rail();
                let at = items.iter().position(|it| *it == item).unwrap_or(0);
                items.get(step(at, items.len().max(1))).copied().map(RailFocus::Right)
            }
            None => None,
        };
    }

    /// The keyboard onto the drawer's rail, on the item shown, while it has an item.
    fn enter_drawer_rail(&mut self, effects: &mut Vec<Effect>) {
        let Some(item) = self.rail_selected().or(self.rail().first().copied()) else {
            return;
        };
        self.leave_right_zone(effects);
        self.rail_focus = Some(RailFocus::Right(item));
    }

    /// A section's list, with the keyboard on the row it was on when it was left, else its first.
    pub(crate) fn open_section(&mut self, section: Section, effects: &mut Vec<Effect>) {
        self.leave(effects);
        self.rail_focus = None;
        self.set_sidebar(Some(section));
        let kept = self.list_kept.0.filter(|(of, _)| *of == section).map(|(_, row)| row);
        let rows = self.list_rows().len();
        self.list = Some(kept.filter(|row| *row < rows).unwrap_or_else(|| self.first_row()));
    }

    /// Back from a zone to the focused pane, the one it was entered from (nothing in a zone
    /// moves pane focus), if it is still on show; else to the pane at the workspace's edge on
    /// the zone's side (`side`).
    fn back_to_pane(&mut self, side: Dir, effects: &mut Vec<Effect>) {
        (self.rail_focus, self.list) = (None, None);
        let leaves = self.layout.as_ref().map(Node::leaves).unwrap_or_default();
        let back = self.focused.filter(|pane| leaves.contains(pane));
        let edge = || {
            leaves.iter().copied().find(|pane| self.layout.as_ref().is_some_and(|l| l.neighbor(*pane, side).is_none()))
        };
        if let Some(pane) = back.or_else(edge) {
            self.focus(pane, effects);
        }
    }

    /// A rail keeps the keyboard only while nothing else has taken it, and its place is there.
    pub(super) fn settle_zone(&mut self) {
        let taken = self.list.is_some()
            || self.holds_keyboard()
            || self.live.is_some()
            || self.chat_keys()
            || self.mark_input.is_some();
        // An item gone from the drawer's rail takes the keyboard off it.
        let gone = matches!(self.rail_focus, Some(RailFocus::Right(item)) if !self.rail().contains(&item));
        if taken || gone {
            self.rail_focus = None;
        }
        // The rail folded or unfolded under the keys: on the … for a tool, or the first tool for it.
        self.rail_focus = match self.rail_focus {
            Some(RailFocus::Left(section)) => Some(self.rail_stop(section)),
            Some(RailFocus::More) if !self.rail_folded() => {
                self.sections().into_iter().find(|s| s.tool()).map(RailFocus::Left)
            }
            focus => focus,
        };
    }

    /// The left rail's foot, its tools and the transcript (`rail_transcript`), folds into one …
    /// while, all drawn, it would leave the sections fewer than `TOP_CELLS` cells: a short window.
    /// e.g. 4 cells in 5 cells' room fold. One cell alone stays: the … would save nothing.
    pub fn rail_folded(&self) -> bool {
        let foot = self.sections().iter().filter(|s| s.tool()).count() + usize::from(self.rail_transcript());
        foot > 1 && self.rail_room.is_some_and(|room| room < foot + TOP_CELLS)
    }

    /// The transcript's cell is in the left rail's foot, while one can be had.
    pub fn rail_transcript(&self) -> bool {
        self.listen_item()
    }

    /// The left rail's room in cells, as last laid out.
    pub fn rail_room(&self) -> Option<usize> {
        self.rail_room
    }

    /// The left rail's keyboard stops, top to bottom as drawn: its tools folded, one … for them.
    fn rail_stops(&self) -> Vec<RailFocus> {
        let mut stops: Vec<RailFocus> = self.sections().into_iter().map(|s| self.rail_stop(s)).collect();
        stops.dedup();
        stops
    }

    /// Where `section` is on the left rail for the keys: a folded tool's is the ….
    fn rail_stop(&self, section: Section) -> RailFocus {
        if section.tool() && self.rail_folded() { RailFocus::More } else { RailFocus::Left(section) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::Feature;
    use crate::model::{Axis, Kind, Mode, Origin};

    fn user(m: &mut Model, dir: Dir) -> Target {
        m.update(Action::FocusDir { dir }.sent_by(Origin::User));
        m.focus_target()
    }

    #[test]
    fn left_goes_to_the_list_then_the_rail_and_right_comes_back() {
        let mut m = Model::default();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        assert_eq!(m.focus_target(), Target::Pane(2));
        // A client's move stops at the panes, as before.
        m.update(Action::FocusDir { dir: Dir::Left }.sent_by(Origin::Socket));
        m.update(Action::FocusDir { dir: Dir::Left }.sent_by(Origin::Socket));
        assert_eq!(m.focus_target(), Target::Pane(1));
        // No section open: the rail, on its first cell. ↓ moves; → opens that section's list.
        assert_eq!((user(&mut m, Dir::Left), m.mode()), (Target::Rail(Section::Repos), Mode::List));
        m.update(Action::ListMove { delta: 3 }.sent_by(Origin::User));
        assert_eq!(m.focus_target(), Target::Rail(Section::Marks));
        assert!(matches!(user(&mut m, Dir::Right), Target::List(_)));
        assert_eq!(m.sidebar(), Some(Section::Marks));
        // ← goes back to the rail; → the list again; → once more the pane it came from.
        assert_eq!(user(&mut m, Dir::Left), Target::Rail(Section::Marks));
        assert!(matches!(user(&mut m, Dir::Right), Target::List(_)));
        assert_eq!(user(&mut m, Dir::Right), Target::Pane(1));
        // The keys left the sidebar for the pane: it closed, and left of the panes is the rail again.
        assert_eq!(m.sidebar(), None);
        // A client's key on a rail does nothing, with a reason.
        let rail = user(&mut m, Dir::Left);
        assert_eq!(m.refusal(&Action::ListMove { delta: 1 }, Origin::Socket), Some(RAILS_USERS));
        // Esc leaves to the pane.
        m.update(Action::LeaveList.sent_by(Origin::User));
        assert_eq!((rail, m.focus_target()), (Target::Rail(Section::Repos), Target::Pane(1)));
    }

    /// The Tasks cell's dot showed only while Tasks was open.
    #[test]
    fn the_tasks_cell_is_marked_whichever_section_is_open() {
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "one".into() });
        m.update(Action::ComposeSubmit { open: true });
        let marked = |m: &Model| SECTIONS.into_iter().filter(|s| m.section_marked(*s)).collect::<Vec<_>>();
        assert_eq!(marked(&m), []);
        let needs = crate::tasks::State::NeedsYou;
        m.update(Action::TaskSetState { id: 1, state: needs }.sent_by(Origin::System));
        for open in [Some(Section::Tasks), Some(Section::Repos), None] {
            m.set_sidebar(open);
            assert_eq!(marked(&m), [Section::Tasks], "{open:?}");
        }
        m.update(Action::TaskSetState { id: 1, state: crate::tasks::State::Running }.sent_by(Origin::System));
        assert_eq!(marked(&m), []);
    }

    /// A click on a pane while a rail had the keyboard left the keys with the rail.
    #[test]
    fn a_pane_taken_another_way_takes_the_keyboard_from_the_rail() {
        let mut m = Model::default();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        user(&mut m, Dir::Left);
        m.update(Action::Focus { pane: 1 }.sent_by(Origin::User));
        assert_eq!((m.focus_target(), m.mode()), (Target::Pane(1), Mode::Normal));
        // The user's opening gives its list the keyboard; Esc closes it, back to the pane.
        m.update(Action::TaskAdd {
            title: "a".into(),
            priority: 3,
            state: crate::tasks::State::Captured,
            tab: None,
            assign: Default::default(),
        });
        m.update(Action::TaskAdd {
            title: "b".into(),
            priority: 3,
            state: crate::tasks::State::Captured,
            tab: None,
            assign: Default::default(),
        });
        m.update(Action::ToggleSection { section: Section::Tasks });
        let first = m.focus_target();
        m.update(Action::ListMove { delta: 1 }.sent_by(Origin::User));
        assert_eq!((first, m.focus_target()), (Target::List(1), Target::List(2)));
        m.update(Action::LeaveList.sent_by(Origin::User));
        assert_eq!((m.sidebar(), m.focus_target()), (None, Target::Pane(1)));
        // Esc on the rail goes back to the pane focused.
        assert_eq!(user(&mut m, Dir::Left), Target::Rail(Section::Repos));
        m.update(Action::LeaveList.sent_by(Origin::User));
        assert_eq!(m.focus_target(), Target::Pane(1));
    }

    #[test]
    fn with_the_inspector_open_right_goes_into_its_rows_and_left_comes_back() {
        let mut m = Model::default();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::InspectorOpen { pane: 2, app: "Notes".into() });
        m.update(Action::Focus { pane: 2 });
        // Its pane (3), beside 2: its rows take the keys.
        assert_eq!((user(&mut m, Dir::Right), m.mode()), (Target::Pane(3), Mode::Inspect));
        // Nothing lies beyond it.
        assert_eq!(user(&mut m, Dir::Right), Target::Pane(3));
        assert_eq!(user(&mut m, Dir::Left), Target::Pane(2));
    }

    /// The one of Taloplex's own `config.builtins.ts`.
    const SKILLS: Section = Section::Own(0);

    fn built_in(m: &mut Model, sections: &str) {
        use crate::model::config_ts::{Registered, Step};
        let said = Ok(Registered {
            commands: vec![],
            sections: serde_json::from_str(sections).expect("sections"),
            ..Default::default()
        });
        m.update(Action::ConfigTs(Step::BuiltIn { said }).sent_by(Origin::System));
    }

    /// The left rail with room for `cells`, Skills, Calendar and Marks its tools, and a pane.
    fn rail_of(cells: usize) -> Model {
        let mut m = Model::default();
        built_in(&mut m, r#"[{"title": "Skills", "icon": "book"}]"#);
        m.calendar.on = true;
        // Without Machines, and with no code view in place of Changes: four tools.
        m.features = m.features.with(Feature::Workers, false).with(Feature::SideRail, false);
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::RailRoom { cells });
        m
    }

    #[test]
    fn changes_is_on_the_rail_only_without_the_code_view() {
        let mut m = rail_of(0);
        assert!(m.sections().contains(&Section::Changes));
        m.features = m.features.with(Feature::SideRail, true);
        assert!(!m.sections().contains(&Section::Changes));
        m.update(Action::ToggleSection { section: Section::Changes });
        assert_ne!(m.sidebar(), Some(Section::Changes), "nor opened by a request");
    }

    #[test]
    fn a_short_rail_folds_its_tools_when_its_sections_would_keep_fewer_than_two_cells() {
        let tools = [SKILLS, Section::Calendar, Section::Marks, Section::Changes];
        assert!(tools.iter().all(|s| rail_of(0).sections().contains(s)), "{:?}", rail_of(0).sections());
        // Not drawn yet: whole. Room for the four and two more: whole; one less: folded.
        assert!(!Model::default().rail_folded());
        assert!(!rail_of(4 + TOP_CELLS).rail_folded());
        assert!(rail_of(4 + TOP_CELLS - 1).rail_folded());
        // The transcript's cell asks one more.
        let mut m = rail_of(4 + TOP_CELLS);
        m.listen.available = true;
        assert!(m.rail_folded());
        // Marks and Changes alone are two: they fold together.
        let mut m = rail_of(0);
        built_in(&mut m, "[]");
        m.calendar.on = false;
        assert!(m.rail_folded());
    }

    #[test]
    fn folded_the_keys_go_down_the_sections_then_stop_once_on_the_more() {
        let mut m = rail_of(3);
        assert_eq!(user(&mut m, Dir::Left), Target::Rail(Section::Repos));
        let mut seen = vec![m.focus_target()];
        for _ in 0..m.sections().len() {
            seen.push(user(&mut m, Dir::Down));
        }
        let top = m.sections().into_iter().filter(|s| !s.tool()).map(Target::Rail);
        let drawn: Vec<Target> = top.chain([Target::RailMore]).collect();
        assert_eq!(seen[..drawn.len()], drawn[..], "{seen:?}");
        // On round: back to Repos. Up from Repos: the ….
        assert_eq!(seen[drawn.len()], Target::Rail(Section::Repos));
        m.rail_focus = Some(RailFocus::Left(Section::Repos));
        assert_eq!(user(&mut m, Dir::Up), Target::RailMore);
        // ↵ and → on it are the shell's (it opens the menu where the … is drawn); ← nothing; Esc back.
        m.update(Action::ListChoose { axis: Axis::Right }.sent_by(Origin::User));
        assert_eq!((user(&mut m, Dir::Right), user(&mut m, Dir::Left)), (Target::RailMore, Target::RailMore));
        m.update(Action::LeaveList.sent_by(Origin::User));
        assert_eq!(m.focus_target(), Target::Pane(1));
    }

    #[test]
    fn the_rail_folding_under_the_keys_moves_them_to_the_more_and_back() {
        let mut m = rail_of(9);
        m.rail_focus = Some(RailFocus::Left(Section::Calendar));
        m.update(Action::RailRoom { cells: 3 });
        assert_eq!(m.focus_target(), Target::RailMore);
        m.update(Action::RailRoom { cells: 9 });
        assert_eq!(m.focus_target(), Target::Rail(SKILLS));
        // A folded tool's list, left by ←: on to the ….
        m.update(Action::RailRoom { cells: 3 });
        m.rail_focus = None;
        m.update(Action::ToggleSection { section: Section::Marks });
        assert_eq!(m.focus_target(), Target::List(0));
        assert_eq!(user(&mut m, Dir::Left), Target::RailMore);
    }

    #[test]
    fn the_mores_menu_lists_the_folded_tools_and_one_opens_its_section() {
        use crate::row_menu::{Item, MenuOf};
        let open = Action::RowMenu { row: MenuOf::RailTools, dots: None, keys: true };
        // Whole, there is no …: no menu.
        let mut m = rail_of(9);
        m.update(open.clone().sent_by(Origin::User));
        assert!(m.row_menu().is_none());
        let mut m = rail_of(3);
        m.update(open.clone().sent_by(Origin::User));
        let items = m.row_menu().map(|(_, items)| items);
        assert_eq!(
            items,
            Some(vec![
                Item::Tool(SKILLS),
                Item::Tool(Section::Calendar),
                Item::Tool(Section::Marks),
                Item::Tool(Section::Changes)
            ])
        );
        // A client's is refused: the rail is the user's.
        let mut client = rail_of(3);
        client.update(open.clone().sent_by(Origin::Socket));
        assert!(client.row_menu().is_none());
        // ↓ ↵: Calendar opens, as its cell's click; the menu is gone.
        m.update(Action::RowMenuMove { delta: 1 }.sent_by(Origin::User));
        m.update(Action::RowMenuChoose { index: None }.sent_by(Origin::User));
        assert_eq!((m.sidebar(), m.row_menu().is_none()), (Some(Section::Calendar), true));
        // ↵ on one, as ↵ on its cell: its list with the keys, and never closed by it.
        for _ in 0..2 {
            m.update(open.clone().sent_by(Origin::User));
            m.update(Action::RowMenuChoose { index: None }.sent_by(Origin::User));
            assert_eq!((m.sidebar(), m.focus_target()), (Some(SKILLS), Target::List(0)));
        }
        // ← from its list: on the …, the section still open (the sidebar not pinned).
        assert_eq!((user(&mut m, Dir::Left), m.sidebar()), (Target::RailMore, Some(SKILLS)));
        m.update(Action::LeaveList.sent_by(Origin::User));
        // The transcript folds too, last, as drawn; its pick does its cell's click: shown over the
        // panes, again hidden.
        m.listen.available = true;
        m.update(open.clone().sent_by(Origin::User));
        let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
        assert_eq!(items.last(), Some(&Item::TranscriptShow), "{items:?}");
        m.update(Action::RowMenuClose.sent_by(Origin::User));
        for shown in [true, false] {
            m.update(open.clone().sent_by(Origin::User));
            m.update(Action::RowMenuChoose { index: Some(4) }.sent_by(Origin::User));
            assert_eq!((m.transcript_left(), m.row_menu().is_none()), (shown, true));
        }
        // Unfolded under it, the open menu closes.
        m.update(open.sent_by(Origin::User));
        m.update(Action::RailRoom { cells: 9 });
        assert!(m.row_menu().is_none());
    }
}
