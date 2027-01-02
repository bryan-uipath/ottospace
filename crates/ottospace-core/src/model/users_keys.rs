//! Who put the keyboard where it is. A request takes `a`, `d`, ↵ and digits, and a letter typed for a terminal is an
//! answer once the keyboard has moved under it. So a request that waits has the keyboard only where the user's own
//! step put it, and what another's step put there leaves as one comes.

use super::{Action, Effect, Envelope, Mode, Model, Origin, PaneId, Section};
use crate::list::ListRow;
use crate::talk::Subject;
use crate::tasks::TaskId;
use crate::transcript::View;

/// Why a client's ⌘L onto a waiting request is refused.
pub const REQUEST_USERS: &str = "a request waits there: only the user moves the keyboard onto it";

/// Why its ⌘L into an agent's own terminal is refused: what it asks there, ottospace doesn't see.
pub const TERMINAL_USERS: &str = "its agent's terminal may ask at any time: only the user moves the keyboard into it";

/// What has the keyboard, of what may ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Keyed {
    /// The drawer's conversation, and its picked tab.
    Talk(Subject, Subject),
    /// A city's card, of this task.
    City(TaskId),
}

/// The user's part in it (`Model::users_keys`). No part of what the model shows, so its `Debug` says nothing of it.
#[derive(Clone, Default)]
pub(crate) struct UsersKeys {
    /// Where their own step last put the keyboard, while it is there.
    at: Option<Keyed>,
    /// The step being run is theirs, from a place that is.
    step: bool,
    /// It put the keyboard there, though it was there already (⌘L, a click).
    put: bool,
    /// It follows the user there, or goes back to them, whoever's step it is (`keys_stay_users`).
    stay: bool,
    /// The pane in focus before another moved the keyboard, which gets it back.
    from: Option<PaneId>,
    /// Another opened the list or the menu that has the keyboard: a letter the user types for a terminal may choose
    /// in it.
    others: bool,
    /// Another opened the new-task box that is open: ↵ typed for a terminal may start its task.
    boxed: bool,
    /// What the list selects by the user's own steps alone, since they opened it. None: not the user's, or no list.
    row: Option<Selected>,
    /// What a key gives now, and since when it was in front of them, by the shell's clock (`keys_seen`).
    shown: Option<(Gives, u64)>,
    /// The pane the user's own step last put the keyboard in, while it is there.
    pane: Option<PaneId>,
}

impl std::fmt::Debug for UsersKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UsersKeys")
    }
}

/// A yes that a key gives: ⌘↵ to a machine, ⌥⌘C to this pane's ask to copy.
#[derive(Clone, Copy, PartialEq)]
enum Gives {
    Pair,
    Copy(PaneId, u64),
}

/// The list's section and its selected row: its index says nothing once the rows change. No row: a section without any
/// (Machines), still that section and no other.
type Selected = (Option<Section>, Option<ListRow>);

impl Model {
    /// One step (`update_step`), then whose the keyboard is. A request that waits has it only by the user's own move
    /// there, from a place they put it: not from a list, a menu or a conversation another put it in.
    pub fn update(&mut self, sent: impl Into<Envelope>) -> Vec<Effect> {
        let sent = sent.into();
        let theirs = sent.origin == Origin::User;
        // ⌘L, and a click in the conversation or on what names it (a task's row, its waiting line): the user's,
        // wherever the keyboard was. ↵ in a list is `ListChoose`, and a client's of these are refused.
        let goes = matches!(
            sent.action,
            Action::TalkKeys { on: true }
                | Action::TaskTalk { .. }
                | Action::TaskCard { .. }
                | Action::SessionOpen { .. }
        );
        let goes_pane = matches!(sent.action, Action::Focus { .. });
        // A section the user names, new in a list no other opened: theirs, whatever slid under the selection before.
        let names = match sent.action {
            Action::ToggleSection { section }
                if theirs && !self.users_keys.others && self.sidebar() != Some(section) =>
            {
                Some(section)
            }
            _ => None,
        };
        let (was, focused, mode) = (self.keyed(), self.focused, self.mode());
        let users_was = was.is_none() || self.keys_are_users();
        // A client that changes what is selected takes it from the user, though it puts the same back.
        let clients = !theirs && sent.origin != Origin::System && self.users_keys.row.is_some();
        let row = if theirs || clients { self.selected() } else { None };
        let own_list = row.is_some() && row == self.users_keys.row;
        let (listed, terminal) = (self.list.is_some(), self.in_terminal());
        let user = theirs && (goes || !self.users_keys.others && (own_list || !listed));
        // Out of a box another opened, only a move they name is theirs.
        let boxed = mode == Mode::Compose && self.users_keys.boxed && !goes && !goes_pane;
        let composed = self.compose.is_some();
        let outer = std::mem::replace(&mut self.users_keys.step, user && !boxed);
        let mut effects = self.update_step(sent);
        self.users_keys.step = outer;
        let (put, stay) = (std::mem::take(&mut self.users_keys.put), std::mem::take(&mut self.users_keys.stay));
        let now = self.keyed();
        // ↵ or ⌃G where a client put the keyboard leaves it a client's.
        let users = stay || user && !boxed && (users_was || goes || now != was);
        if put || stay || now != was {
            self.users_keys.from = focused.filter(|_| now.is_some() && !users);
            self.users_keys.at = now.filter(|_| users);
        }
        if theirs {
            let named = names.is_some() && self.sidebar() == names;
            let own = if listed { own_list || named } else { user };
            self.users_keys.row = self.selected().filter(|_| own);
        } else if clients && self.selected() != row {
            self.users_keys.row = None;
        }
        let menu = |mode| {
            matches!(
                mode,
                Mode::List | Mode::Pick | Mode::Palette | Mode::Clone | Mode::Sneak | Mode::Inline | Mode::Confirm
            )
        };
        let now = self.mode();
        // The rail and a list are one mode: a client's step from one to the other opens it.
        let same = now == mode && (theirs || self.list.is_some() == listed);
        self.users_keys.others = menu(now) && if same { self.users_keys.others } else { !user };
        self.keys_taken_back(&mut effects);
        // A terminal put in the pane they were in is one they did not go to.
        if self.focused != focused || user && goes_pane || !terminal && self.in_terminal() {
            self.users_keys.pane = self.focused.filter(|_| user && !boxed);
        }
        self.users_keys.boxed = self.compose.is_some() && if composed { self.users_keys.boxed } else { !user };
        let gives = self.gives();
        self.users_keys.shown.take_if(|(of, _)| gives != Some(*of));
        effects
    }

    /// None with no list open: its rows are read only then.
    fn selected(&self) -> Option<Selected> {
        let at = self.list?;
        Some((self.sidebar(), self.list_rows().into_iter().nth(at)))
    }

    /// The list that has the keyboard is as the user's own steps left it.
    fn list_is_users(&self) -> bool {
        !self.users_keys.others && self.selected().is_some_and(|now| self.users_keys.row == Some(now))
    }

    fn in_terminal(&self) -> bool {
        self.focused.and_then(|id| self.pane(id)).is_some_and(|pane| pane.kind == super::Kind::Terminal)
    }

    fn gives(&self) -> Option<Gives> {
        let copy = self.copy_key().map(|(pane, ask)| Gives::Copy(pane, ask));
        copy.or_else(|| self.pair_shows().then_some(Gives::Pair))
    }

    /// The shell's word as it draws, and as its window goes behind another app, by a clock that only goes forward: what a
    /// key gives now is in front of the user. None: Taloplex is behind another app.
    pub fn keys_seen(&mut self, now: Option<u64>) {
        let gives = self.gives();
        let kept = self.users_keys.shown.filter(|(of, _)| gives == Some(*of));
        self.users_keys.shown = now.and_then(|now| kept.or(gives.map(|of| (of, now))));
    }

    /// In front of them a moment, so the key is never one pressed for what was there before.
    fn gives_at(&self, now: u64) -> Option<Gives> {
        let (of, at) = self.users_keys.shown?;
        (self.gives() == Some(of) && now >= at.saturating_add(crate::copy_ask::GUARD_MS)).then_some(of)
    }

    /// `copy_key`, once ⌥⌘C may answer it.
    pub fn copy_key_at(&self, now: u64) -> Option<(PaneId, u64)> {
        match self.gives_at(now)? {
            Gives::Copy(pane, ask) => Some((pane, ask)),
            Gives::Pair => None,
        }
    }

    /// The pane whose program asks to copy, and the ask, that ⌥⌘C answers: in the terminal the user put the keyboard
    /// in, so a client that moves it has them answer no other program's. Not while the sidebar or the drawer floats
    /// over the panes: it may cover the ask, and a client opens either without taking the keyboard.
    pub fn copy_key(&self) -> Option<(PaneId, u64)> {
        let floats = self.on_left.is_some() && !self.sidebar_pinned || !self.drawer_collapsed();
        if floats || self.rail_over() || self.curtain.is_some() || self.slot_dialog.is_some() {
            return None;
        }
        let pane =
            self.keyboard_terminal().filter(|pane| self.keys_to_pane() && self.users_keys.pane == Some(*pane))?;
        self.copy_asks.get(&pane).filter(|ask| !ask.too_large).map(|ask| (pane, ask.id))
    }

    /// The pairing takes its code's letters and a paste: Machines' list has the keyboard, with no menu nor the
    /// Curtain over it.
    pub fn pairing_types(&self) -> bool {
        let listed = self.pairing.is_some() && self.sidebar() == Some(Section::Machines);
        let over = || self.ask_covered() || self.agent.menu.is_some() || self.curtain.is_some();
        listed && self.list.is_some() && self.mode() == Mode::List && !over()
    }

    /// And Esc, ↵ and ⌘↵, which Ask's card takes while it proposes.
    pub fn pairing_keys(&self) -> bool {
        let asks = || {
            let ask = self.ask_keys();
            ask.escape || ask.enter || ask.send
        };
        self.pairing_types() && !asks()
    }

    /// Pair shows, allowed on the worker, in the Machines list the user opened, with nothing over it.
    pub fn pair_shows(&self) -> bool {
        let allowed = matches!(self.pairing, Some(crate::workers::Pairing::Compare { allowed: true, .. }));
        allowed && self.pairing_keys() && self.list_is_users() && !self.rail_over()
    }

    /// The side rail, out on the only display, may cover a button in our window: its apps, its box, its edge.
    fn rail_over(&self) -> bool {
        self.side_rail().is_some_and(|rail| rail.alone && rail.out)
    }

    /// ⌘↵ is Pair.
    pub fn pair_key(&self, now: u64) -> bool {
        self.gives_at(now) == Some(Gives::Pair)
    }

    /// A request that waits where the user did not put the keyboard: it goes back to the pane it came from.
    fn keys_taken_back(&mut self, effects: &mut Vec<Effect>) {
        if self.keys_are_users() {
            return;
        }
        let asks = self.talk_asks();
        let talk = self.talk.as_mut().filter(|talk| talk.keys && asks);
        let taken = talk.map(|talk| talk.keys = false).is_some();
        self.city_card.iter_mut().for_each(|card| card.keys = false);
        let from = self.users_keys.from.take_if(|_| taken);
        let Some(id) = from.filter(|id| self.focused != Some(*id)) else { return };
        if self.layout.as_ref().is_some_and(|layout| layout.leaves().contains(&id)) {
            self.focus(id, effects);
        }
    }

    fn keyed(&self) -> Option<Keyed> {
        if let Some(card) = self.city_card.filter(|card| card.keys) {
            return Some(Keyed::City(card.task));
        }
        let talk = self.talk.as_ref().filter(|talk| talk.keys)?;
        Some(Keyed::Talk(talk.task.clone(), self.lane(&talk.task)))
    }

    /// The keyboard is in the conversation, or a city's card, because the user put it there: what gives it back to
    /// the conversation later (a closed palette, the box, a workspace) gives back only that.
    pub(crate) fn keys_are_users(&self) -> bool {
        let now = self.keyed();
        now.is_some() && now == self.users_keys.at
    }

    /// The step being run may put the keyboard on a request that waits: the user's, or one that gives them back
    /// their place (`keys_stay_users`). Noted, if so.
    pub(super) fn may_key_request(&mut self) -> bool {
        self.users_keys.put |= self.users_keys.step;
        self.users_keys.step || self.users_keys.stay
    }

    /// The keyboard follows the user's own words there, their conversation's new name, or goes back to their place
    /// as what was over it closes: theirs, whoever's step it is.
    pub(super) fn keys_stay_users(&mut self) {
        self.users_keys.stay = true;
    }

    /// A request waits in the drawer's conversation, or may: its CLI's own terminal asks unseen by ottospace.
    pub(super) fn talk_asks(&self) -> bool {
        self.request_refusal().is_some()
    }

    /// Why a client puts no keyboard there now.
    pub(super) fn request_refusal(&self) -> Option<&'static str> {
        let of = self.addressed(&self.talk.as_ref()?.task);
        if self.chat(&of).is_some_and(|chat| chat.card_shown().is_some()) {
            return Some(REQUEST_USERS);
        }
        (self.talk_live(&of) && self.talk_view(&of) == View::Terminal).then_some(TERMINAL_USERS)
    }
}

#[cfg(test)]
mod tests {
    use super::super::chat::tests::{card, events, two_live};
    use super::super::{Axis, Kind};
    use super::*;

    /// A conversation on show whose request waits, and the user in a terminal beside it.
    fn asked_beside() -> (Model, Subject) {
        let (mut m, of) = beside();
        ask(&mut m, &of);
        (m, of)
    }

    /// The terminal the user is in.
    fn there(m: &Model) -> bool {
        m.mode() == Mode::Normal && m.focused.and_then(|id| m.pane(id)).is_some_and(|p| p.kind == Kind::Terminal)
    }

    fn beside() -> (Model, Subject) {
        let mut m = two_live();
        let of = m.talk.as_ref().unwrap().task.clone();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let talk = m.talk.as_ref().unwrap();
        assert!(talk.open && !talk.keys && talk.task == of, "{talk:?}");
        (m, of)
    }

    fn ask(m: &mut Model, of: &Subject) {
        events(m, of, vec![crate::transcript::Event::TurnStarted, card(1, false)]);
        assert!(m.talk_asks());
    }

    /// The user's next letter would answer: the conversation has the keyboard.
    fn answers(m: &Model) -> bool {
        m.talk_asks() && m.talk.as_ref().is_some_and(|talk| talk.keys)
    }

    /// Focus put there by a client while nothing waited.
    fn clients_there() -> (Model, Subject) {
        let (mut m, of) = beside();
        m.update(Action::TalkKeys { on: true }.sent_by(Origin::Socket));
        assert_eq!(m.mode(), Mode::Talk, "no request: as ever");
        (m, of)
    }

    #[test]
    fn a_client_moves_no_keyboard_onto_a_request_and_the_user_does() {
        let (mut m, _) = asked_beside();
        let keys = || Action::TalkKeys { on: true };
        assert_eq!(m.refusal(&keys(), Origin::Socket), Some(REQUEST_USERS));
        for origin in [Origin::Socket, Origin::System] {
            m.update(keys().sent_by(origin));
            assert!(!m.talk.as_ref().unwrap().keys, "{origin:?}");
        }
        m.update(keys());
        assert!(answers(&m));
        // There already, by the user: another's changes nothing.
        assert_ne!(m.refusal(&keys(), Origin::Socket), Some(REQUEST_USERS));
        m.update(keys().sent_by(Origin::Socket));
        assert!(answers(&m));
    }

    /// The keyboard is moved first, and the request comes after.
    #[test]
    fn a_request_takes_no_keyboard_a_client_put_there_and_the_users_own_move_does() {
        let (mut m, of) = clients_there();
        // Typed for the terminal, and gone into the draft: no move of theirs.
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("c".into()) });
        ask(&mut m, &of);
        assert!(there(&m), "back in the terminal: {:?}", m.focused);
        m.update(Action::TalkKeys { on: true });
        assert!(answers(&m), "the user's ⌘L or click");
    }

    /// ↵ typed for a terminal starts the task of a box a client opened: its conversation is not where the user went.
    #[test]
    fn a_task_started_from_a_clients_box_makes_no_keyboard_the_users() {
        for by in [Origin::Socket, Origin::User] {
            for covered in [false, true] {
                let (mut m, _) = beside();
                assert!(there(&m));
                m.update(Action::OpenCompose { text: "fix the zoom".into() }.sent_by(by));
                if covered {
                    let (word, size, panes) =
                        ("7c1e9d2f4a6b".into(), [1000., 500.], vec![(1, [300., 40., 350., 400.])]);
                    let facts = crate::bug::RepoFacts { path: "/repo".into(), exists: true, git: true };
                    m.update(Action::BugRepo { facts: Some(facts) }.sent_by(Origin::System));
                    let (controls, motion) = (vec![], vec![]);
                    m.update(Action::BugStart {
                        word,
                        size,
                        controls,
                        panes,
                        picture: false,
                        beside: None,
                        motion,
                        at: 0,
                    });
                    assert_eq!(m.mode(), Mode::Annotate);
                    m.update(Action::BugCancel);
                }
                assert_eq!(m.mode(), Mode::Compose, "{by:?}");
                m.update(Action::ComposeSubmit { open: true });
                let talk = m.talk.as_ref().unwrap();
                assert!(talk.open && talk.keys, "its conversation has the keyboard: {talk:?}");
                let of = talk.task.clone();
                m.update(Action::AgentStarted { task: of.clone(), session: None, at: 1 }.sent_by(Origin::System));
                ask(&mut m, &of);
                assert_eq!(answers(&m), by == Origin::User, "{by:?}, covered: {covered}");
                m.update(Action::TalkKeys { on: true });
                assert!(answers(&m), "the user's ⌘L, {by:?}");
            }
        }
    }

    /// Closed, a client's box leaves the user's list theirs.
    #[test]
    fn a_clients_box_over_the_users_list_leaves_it_theirs() {
        let (mut m, _) = listed(Section::Tasks);
        m.update(Action::FocusList);
        assert!(m.list_is_users());
        m.update(Action::OpenCompose { text: "theirs".into() }.sent_by(Origin::Socket));
        assert_eq!(m.mode(), Mode::Compose);
        m.update(Action::CloseCompose);
        assert_eq!((m.mode(), m.list_is_users()), (Mode::List, true));
    }

    /// A client opens the list onto the conversation: the Space of the user's `git add` opens it, and `a` answers nothing.
    #[test]
    fn a_space_typed_into_a_clients_list_puts_no_keyboard_on_a_request() {
        for by in [Origin::Socket, Origin::User] {
            let listed = || listed(Section::Tasks).0;
            let rows = listed().list_rows().len();
            let opened = (0..rows).filter(|row| {
                let mut m = listed();
                m.update(Action::FocusList.sent_by(by));
                let delta = *row as i32 - m.list.unwrap_or_default() as i32;
                m.update(Action::ListMove { delta }.sent_by(by));
                m.update(Action::ListChoose { axis: Axis::Right });
                answers(&m)
            });
            assert_eq!(opened.count() > 0, by == Origin::User, "{by:?}, of {rows}");
        }
    }

    /// The list is a client's, its rows changed since: a click names its task, and ↵ there doesn't.
    #[test]
    fn the_users_click_on_a_task_takes_the_keyboard_to_its_request_from_any_list() {
        for click in [|id| Action::TaskTalk { id }, |id| Action::TaskCard { id, ticket: None }] {
            let (mut m, of) = listed(Section::Tasks);
            m.update(Action::FocusList.sent_by(Origin::Socket));
            m.update(new_task().sent_by(Origin::System));
            let id = of.task().unwrap();
            m.update(click(id).sent_by(Origin::Socket));
            assert!(!answers(&m), "a client's");
            m.update(click(id));
            assert!(answers(&m), "the user's");
        }
    }

    /// `asked_beside`, with this section open.
    fn listed(section: Section) -> (Model, Subject) {
        let (mut m, of) = asked_beside();
        m.set_sidebar(Some(section));
        (m, of)
    }

    /// The user goes to row `at` of the open section.
    fn go_to(m: &mut Model, at: usize) {
        m.update(Action::FocusList);
        m.update(Action::ListMove { delta: at as i32 - m.list.unwrap() as i32 });
        assert_eq!(m.list, Some(at));
    }

    /// One that sorts above the others.
    fn new_task() -> Action {
        Action::TaskAdd {
            title: "new".into(),
            priority: 1,
            state: crate::tasks::State::Running,
            tab: None,
            assign: Default::default(),
        }
    }

    /// The same place in the list, another section under it: the user's Space chooses what the client put there.
    #[test]
    fn a_client_changing_the_section_puts_no_request_under_the_users_choice() {
        let at = {
            let (m, of) = listed(Section::Tasks);
            m.list_rows().iter().position(|row| *row == ListRow::Task(of.task().unwrap())).unwrap()
        };
        for by in [Origin::Socket, Origin::User] {
            let (mut m, _) = listed(Section::Repos);
            let repo = |n| crate::repos::Repo {
                name: format!("r{n}"),
                path: format!("/code/r{n}"),
                branch: None,
                worktrees: vec![],
            };
            m.update(Action::SetRepos { repos: (0..4).map(repo).collect() }.sent_by(Origin::System));
            go_to(&mut m, at);
            m.update(Action::ToggleSection { section: Section::Tasks }.sent_by(by));
            assert_eq!(m.list, Some(at), "{by:?}");
            m.update(Action::ListChoose { axis: Axis::Right });
            assert_eq!(answers(&m), by == Origin::User, "{by:?}");
        }
    }

    /// A client puts Tasks in the user's list; the user's own key for Tasks, under the key reference, does nothing: not
    /// theirs by that.
    #[test]
    fn a_section_key_that_does_nothing_makes_no_clients_list_the_users() {
        let tasks = || Action::ToggleSection { section: Section::Tasks };
        let at = {
            let (m, of) = listed(Section::Tasks);
            m.list_rows().iter().position(|row| *row == ListRow::Task(of.task().unwrap())).unwrap()
        };
        let (mut m, _) = listed(Section::Machines);
        m.update(Action::FocusList);
        m.update(tasks().sent_by(Origin::Socket));
        m.list = Some(at);
        for action in [Action::ToggleKeys, tasks(), Action::ToggleKeys] {
            m.update(action);
        }
        assert_eq!((m.sidebar(), m.mode(), m.list), (Some(Section::Tasks), Mode::List, Some(at)));
        m.update(Action::ListChoose { axis: Axis::Right });
        assert!(!answers(&m));
    }

    /// The selected row goes, and the request's slides under the selection: by a client, or by nobody.
    #[test]
    fn a_request_that_slides_under_the_selection_gets_no_keyboard() {
        for by in [Origin::Socket, Origin::System] {
            let (mut m, of) = listed(Section::Tasks);
            let asked = of.task().unwrap();
            // Above the request in its group, and no agent of its own: it can go.
            let Action::TaskAdd { title, priority, tab, assign, .. } = new_task() else { unreachable!() };
            let state = crate::tasks::State::NeedsYou;
            m.update(Action::TaskAdd { title, priority, state, tab, assign }.sent_by(Origin::System));
            let above = m.tasks.list.iter().map(|task| task.id).max().unwrap();
            let at = m.list_rows().iter().position(|row| *row == ListRow::Task(above)).unwrap();
            go_to(&mut m, at);
            m.update(Action::TaskDismiss { id: above }.sent_by(by));
            assert_eq!(m.list_rows().get(at), Some(&ListRow::Task(asked)), "slid: {:?}", m.list_rows());
            assert_eq!(m.list, Some(at));
            m.update(Action::ListChoose { axis: Axis::Right });
            assert!(
                m.talk.as_ref().is_some_and(|talk| talk.open) && !answers(&m),
                "{by:?}: shown, without the keyboard"
            );
        }
    }

    /// Nobody's step slid the request under the selection: a key of the user's that chooses nothing makes it no more
    /// theirs, whatever it is, and their own move to it does.
    #[test]
    fn a_users_key_that_chooses_nothing_takes_no_slid_row_as_theirs() {
        let slid = || {
            let (mut m, of) = listed(Section::Tasks);
            let asked = ListRow::Task(of.task().unwrap());
            let at = m.list_rows().iter().position(|row| *row == asked).unwrap();
            go_to(&mut m, at);
            // As a poll would: another row at the same place, the selection not following.
            m.users_keys.row = Some((m.sidebar(), Some(ListRow::Task(TaskId::MAX))));
            m
        };
        for action in super::super::tests::samples() {
            let mut m = slid();
            let row = m.selected();
            m.update(action.clone());
            if m.list.is_none() || m.selected() != row {
                continue;
            }
            m.update(Action::ListChoose { axis: Axis::Right });
            assert!(!answers(&m), "{action:?}");
        }
        let mut m = slid();
        m.users_keys.row = m.selected();
        m.update(Action::ListMove { delta: 1 });
        m.update(Action::ListMove { delta: -1 });
        m.update(Action::ListChoose { axis: Axis::Right });
        assert!(answers(&m), "a normal move, then ↵");
    }

    /// The user's ↵ typed where a client put the keyboard, before anything asks: still the client's place.
    #[test]
    fn a_users_words_where_a_client_put_the_keyboard_make_it_no_more_theirs() {
        for action in super::super::tests::samples() {
            // ⌘L, and a click on what names a conversation: the user's own move there.
            use Action::{SessionOpen, TalkKeys, TaskCard, TaskTalk};
            if matches!(action, TalkKeys { on: true } | TaskTalk { .. } | TaskCard { .. } | SessionOpen { .. }) {
                continue;
            }
            let (mut m, of) = clients_there();
            let was = m.keyed();
            m.update(action.clone());
            if m.keyed() == was {
                assert!(!m.keys_are_users(), "{action:?} of {of:?}");
            }
        }
    }

    /// A client's fold of the group over the request, and its new row there: the selection follows its row, or the
    /// row that took its place is not the user's choice.
    #[test]
    fn a_clients_fold_or_new_row_leaves_the_users_choice_the_row_they_chose() {
        let rows = listed(Section::Tasks).0.list_rows();
        let headings = rows.iter().filter_map(|row| match row {
            ListRow::Heading(heading) => Some(Action::ToggleGroup { heading: *heading }),
            _ => None,
        });
        for action in headings.chain([new_task()]) {
            for at in 0..rows.len() {
                let (mut m, of) = listed(Section::Tasks);
                go_to(&mut m, at);
                m.update(action.clone().sent_by(Origin::Socket));
                let same = m.selected().is_some_and(|(_, row)| row.as_ref() == Some(&rows[at]));
                m.update(Action::ListChoose { axis: Axis::Right });
                let want = same && rows[at] == ListRow::Task(of.task().unwrap());
                assert_eq!(answers(&m), want, "{action:?}, row {at}");
            }
        }
    }

    /// ⌥⌘C answers the program in the terminal the user is in: not in one a client moved the keyboard to.
    #[test]
    fn a_programs_copy_takes_its_key_only_in_the_terminal_the_user_went_to() {
        let mut m = Model::default();
        for _ in 0..2 {
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        }
        let text = || "x".to_string();
        m.update(Action::CopyAsked { pane: 1, text: text(), now: 5 }.sent_by(Origin::System));
        assert_eq!(m.copy_key(), None, "the user is in the other");
        m.update(Action::Focus { pane: 1 }.sent_by(Origin::Socket));
        assert_eq!((m.focused, m.copy_key()), (Some(1), None), "a client's focus");
        m.update(Action::Focus { pane: 1 });
        assert_eq!(m.copy_key(), Some((1, m.copy_asks[&1].id)), "the user's click there");
        m.update(Action::ZoomOut);
        assert_eq!(m.copy_key(), None, "zoomed out, the ask out of sight");
        m.update(Action::ZoomOut);
        m.update(Action::FocusList);
        assert_eq!(m.copy_key(), None, "the list has the keyboard");
        m.update(Action::FocusList);
        m.update(
            Action::CopyAsked { pane: 1, text: "x".repeat(crate::copy_ask::MOST + 1), now: 9 }.sent_by(Origin::System),
        );
        assert_eq!(m.copy_key(), None, "refused already: nothing to copy");
    }

    /// A client puts a terminal in the empty pane the user is in: its program's ask is not one they went to.
    #[test]
    fn a_terminal_a_client_puts_in_the_users_pane_gives_its_copy_no_key() {
        for by in [Origin::Socket, Origin::User] {
            let mut m = Model::default();
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Empty });
            m.update(Action::Focus { pane: 1 });
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(by));
            assert!(m.focused == Some(1) && m.in_terminal(), "filled: {:?}", m.panes);
            m.update(Action::CopyAsked { pane: 1, text: "x".into(), now: 5 }.sent_by(Origin::System));
            assert_eq!(m.copy_key().is_some(), by == Origin::User, "{by:?}");
        }
    }

    /// The ask under ⌥⌘C changes while something covers it, or Taloplex is behind another app: in front a moment first.
    #[test]
    fn a_copy_takes_its_key_only_after_a_moment_in_front() {
        let moment = crate::copy_ask::GUARD_MS;
        let asked = |text: &str| Action::CopyAsked { pane: 1, text: text.into(), now: 0 }.sent_by(Origin::System);
        let mut m = Model::default();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(asked("a"));
        m.keys_seen(Some(1_000));
        let ready = |m: &Model, at| (m.copy_key_at(at + moment - 1).is_some(), m.copy_key_at(at + moment).is_some());
        assert_eq!(ready(&m, 1_000), (false, true));
        for _ in 0..2 {
            m.update(Action::ToggleKeys.sent_by(Origin::Socket));
        }
        assert_eq!(m.copy_key_at(u64::MAX), None, "covered between two of the shell's words");
        m.keys_seen(Some(1_500));
        m.update(Action::ToggleSection { section: Section::Repos }.sent_by(Origin::Socket));
        m.keys_seen(Some(1_600));
        assert!(m.keyboard_terminal().is_some() && m.copy_key_at(u64::MAX).is_none(), "under a client's sidebar");
        m.update(Action::SidebarPin);
        m.keys_seen(Some(1_700));
        assert_eq!(ready(&m, 1_700), (false, true), "pinned, it is beside the panes");
        m.update(Action::CurtainDraw { now: 1_000, seed: 7 });
        assert!(m.curtain.is_some() && m.copy_key().is_none(), "under the Curtain");
        m.curtain = None;
        assert!(m.copy_key().is_some());
        m.update(Action::SidebarPin);
        m.update(Action::ToggleSection { section: Section::Repos }.sent_by(Origin::Socket));
        m.update(Action::ToggleKeys.sent_by(Origin::Socket));
        m.update(asked("b"));
        m.keys_seen(Some(2_000));
        assert_eq!(m.copy_key_at(u64::MAX), None, "covered");
        m.update(Action::ToggleKeys.sent_by(Origin::Socket));
        m.keys_seen(Some(9_000));
        assert_eq!(ready(&m, 9_000), (false, true));
        m.keys_seen(None);
        assert_eq!(m.copy_key_at(u64::MAX), None, "behind another app");
        m.keys_seen(Some(20_000));
        assert_eq!(ready(&m, 20_000), (false, true));
    }

    /// The user's place under the key reference stays theirs, though a client closes it.
    #[test]
    fn a_client_closing_the_key_reference_gives_the_user_their_request_back() {
        for asks_first in [true, false] {
            let (mut m, of) = beside();
            m.update(Action::TalkKeys { on: true });
            if asks_first {
                ask(&mut m, &of);
            }
            m.update(Action::ToggleKeys);
            m.update(Action::CloseKeys.sent_by(Origin::Socket));
            if !asks_first {
                ask(&mut m, &of);
            }
            assert!(answers(&m), "{asks_first}");
        }
    }

    /// What closes gives the keyboard back: a client's place is no more the user's for it.
    #[test]
    fn the_users_step_over_a_clients_place_makes_it_no_more_theirs() {
        let overs = [
            (Action::ToggleKeys, Action::CloseKeys),
            (Action::OpenCompose { text: String::new() }, Action::CloseCompose),
        ];
        for (open, close) in overs {
            for users in [false, true] {
                let (mut m, of) = clients_there();
                if users {
                    m.update(Action::TalkKeys { on: true });
                }
                m.update(open.clone());
                m.update(close.clone());
                ask(&mut m, &of);
                assert_eq!(answers(&m), users, "{open:?}");
            }
        }
    }

    /// A client starts the labels, or types the first letter: the user's next, typed for a terminal, presses nothing.
    #[test]
    fn a_label_a_client_began_is_not_ended_by_the_users_letter() {
        for clients in 0..3 {
            let (mut m, _) = asked_beside();
            let by = |n: usize| if clients == n { Origin::Socket } else { Origin::User };
            let frame = |n: usize| crate::ax::Frame { x: n as f64 * 30., y: 0., w: 20., h: 20. };
            let source = |n| crate::ax::Source::Own { id: format!("c{n}") };
            let control =
                |n| crate::ax::Target { beside: false, frame: frame(n), source: source(n), clip: None, key: None };
            let targets = (0..40).map(control).collect();
            m.update(Action::Sneak { targets }.sent_by(by(1)));
            let labels = &m.sneak.as_ref().unwrap().targets;
            let label = labels.iter().map(|t| t.label.clone()).find(|label| label.len() == 2).unwrap();
            m.update(Action::SneakType { text: label[..1].into() }.sent_by(by(2)));
            let pressed = m.update(Action::SneakType { text: label[1..].into() });
            assert_eq!(pressed.iter().any(|e| matches!(e, Effect::Activate { .. })), clients == 0, "{clients}");
            assert!(m.sneak.is_none());
        }
    }

    #[test]
    fn a_request_where_the_user_is_takes_their_key_whatever_others_do() {
        let (mut m, of) = beside();
        m.update(Action::TalkKeys { on: true });
        ask(&mut m, &of);
        assert!(answers(&m));
        m.update(Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::Socket));
        assert!(answers(&m), "a client's pane beside takes no keys");
    }

    /// Every action there is, sent by another while the user types in a terminal: the next letter answers nothing.
    #[test]
    fn no_step_of_anothers_makes_the_users_next_letter_an_answer() {
        for action in super::super::tests::samples() {
            for origin in [Origin::Socket, Origin::System] {
                let (mut m, _) = asked_beside();
                m.update(action.clone().sent_by(origin));
                assert!(!answers(&m), "{origin:?}'s {action:?}");
            }
        }
    }
}
