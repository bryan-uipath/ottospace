use super::*;
use crate::ask::{Choice, Chosen, Question};
use crate::features::Features;
use crate::model::{Kind, Mode, Origin};
use crate::tasks::State;
use crate::transcript::{Event, Text};

fn mods() -> crate::keys::Mods {
    crate::keys::Mods::default()
}

/// A task working in a listed checkout, its city in a pane beside its conversation.
fn beside_talk() -> (Model, At) {
    let m = crate::city_replay::Replay::new("/code/app", Features::all()).into_model();
    let at = m.empty_places()[0];
    assert!(m.dedicated_city(at));
    (m, at)
}

fn events(m: &mut Model, events: Vec<Event>) -> Vec<Effect> {
    m.update(Action::AgentEvents { task: Subject::Task(1), events, at: 5 }.sent_by(Origin::System))
}

fn permission(ticket: u64) -> Event {
    let (tool, label, detail) = ("Bash".into(), "git push".into(), Text::new("command: git push"));
    Event::Permission { ticket, tool, label, detail, len: 12, cut: false, claim: Text::default(), questions: vec![] }
}

fn question(ticket: u64) -> Event {
    let options = ["Redis", "SQLite"].map(|l| Choice { label: Text::new(l), description: Text::default() });
    let asked =
        Question { question: Text::new("Which?"), header: Text::new("H"), multi: false, options: options.into() };
    match permission(ticket) {
        Event::Permission { ticket, label, detail, len, cut, claim, .. } => {
            let tool = "AskUserQuestion".into();
            Event::Permission { ticket, tool, label, detail, len, cut, claim, questions: vec![asked] }
        }
        other => other,
    }
}

/// Its agent asks `card` mid-turn, and the user opened it from the city.
fn opened(card: Event) -> (Model, At) {
    let (mut m, at) = beside_talk();
    events(&mut m, vec![Event::TurnStarted, card]);
    let click = m.city_agent_click(at, true, Who::Task(1), Origin::User).unwrap();
    assert_eq!(click, Action::CityCard { step: CardStep::Open { at, task: 1 } });
    m.update(click);
    assert_eq!((m.city_card(), m.mode()), (Some(CityCard { at, task: 1, keys: true }), Mode::Card));
    (m, at)
}

fn step(m: &mut Model, step: CardStep) -> Vec<Effect> {
    m.update(Action::CityCard { step })
}

/// The task's card `ticket`, in the run its agent is in.
fn card(m: &Model, ticket: u64) -> CardId {
    m.card_id(&Subject::Task(1), ticket)
}

fn answer(m: &mut Model, ticket: u64, allow: bool) -> Vec<Effect> {
    let card = card(m, ticket);
    step(m, CardStep::Answer { card, allow })
}

fn press(m: &mut Model, key: &str) -> Vec<Effect> {
    match m.city_card_key(key, mods()) {
        Key::Act(action) => m.update(action),
        _ => Vec::new(),
    }
}

fn answered(effects: &[Effect]) -> Vec<(u64, bool, Option<&str>)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::AgentAnswer { ticket, allow, message, .. } => Some((*ticket, *allow, message.as_deref())),
            _ => None,
        })
        .collect()
}

/// The user's click on a waiting agent opens its card, which has the keyboard; one that waits for nothing
/// goes to its task, as does one in the side rail's backdrop.
#[test]
fn a_click_on_a_waiting_agent_opens_its_card() {
    let (mut m, at) = beside_talk();
    let go = Some(Action::TaskGo { id: Some(1) });
    events(&mut m, vec![Event::TurnStarted]);
    assert_eq!(m.city_agent_click(at, true, Who::Task(1), Origin::User), go);
    let (m, at) = opened(permission(1));
    assert_eq!(m.city_agent_click(at, false, Who::Task(1), Origin::User), go, "no page to draw it");
    assert_eq!(m.city_agent_click(At::Rail, true, Who::Task(1), Origin::User), go);
    assert_eq!(m.city_agent_click(at, true, Who::Task(1), Origin::Socket), None);
    assert!(!m.talk.as_ref().is_some_and(|talk| talk.keys), "one place has the keys");
}

/// `a` allows and `d` denies the one request, wherever it is seen; the building glows once, and the keys
/// go back to the panes. ↵ answers nothing.
#[test]
fn a_key_on_the_card_answers_the_conversations_request() {
    for (key, allow) in [("a", true), ("d", false)] {
        let (mut m, at) = opened(permission(1));
        assert_eq!(press(&mut m, "enter"), []);
        let effects = press(&mut m, key);
        assert_eq!(answered(&effects), [(1, allow, None)]);
        assert!(effects.contains(&Effect::CityGlow { at, task: 1 }));
        assert!(m.chat(&Subject::Task(1)).unwrap().transcript.cards.is_empty());
        assert_eq!((m.city_card(), m.mode()), (None, Mode::Normal));
        assert_eq!(m.tasks.get(1).unwrap().state, State::Running);
    }
}

/// `m` writes a Deny's words in the card: never in the state, the composer's draft untouched. Esc leaves
/// the words, Esc again the card.
#[test]
fn a_deny_from_the_city_carries_the_users_words() {
    let (mut m, _) = opened(permission(1));
    press(&mut m, "m");
    assert_eq!(m.field().map(|(of, _)| of), Some("card"));
    m.update(Action::FieldEdit { edit: Edit::Insert("use zed".into()) });
    assert!(m.field_hidden() && m.dictate_target().is_none());
    let theirs = Action::FieldEdit { edit: Edit::Insert("x".into()) };
    assert_eq!(m.refusal(&theirs, Origin::Socket), Some(chat::USERS_ALONE));
    assert_eq!(answered(&press(&mut m, "enter")), [(1, false, Some("use zed"))]);
    assert_eq!(m.chat(&Subject::Task(1)).unwrap().draft.text(), "");

    let (mut m, _) = opened(permission(1));
    press(&mut m, "m");
    assert_eq!(press(&mut m, "escape"), []);
    assert_eq!((m.mode(), m.field().is_none()), (Mode::Card, true));
    assert_eq!(press(&mut m, "escape"), []);
    assert_eq!(m.city_card(), None);
}

/// Esc closes a question's card too, where in the conversation it declines: it waits still.
#[test]
fn esc_closes_the_card_and_answers_nothing() {
    for card in [permission(1), question(1)] {
        let (mut m, _) = opened(card);
        assert_eq!(press(&mut m, "escape"), []);
        assert_eq!((m.city_card(), m.mode()), (None, Mode::Normal));
        assert_eq!(m.chat(&Subject::Task(1)).unwrap().transcript.cards.len(), 1);
        assert_eq!(m.tasks.get(1).unwrap().state, State::NeedsYou);
    }
}

/// A question's option, by its number and ↵, or its Other… in the user's words.
#[test]
fn a_question_is_answered_from_the_city() {
    let answers = |effects: Vec<Effect>| {
        effects.into_iter().find_map(|e| match e {
            Effect::AgentAnswers { ticket: 1, answers, .. } => Some(answers),
            _ => None,
        })
    };
    let (mut m, _) = opened(question(1));
    press(&mut m, "2");
    assert_eq!(answers(press(&mut m, "enter")), Some(vec![Chosen { options: vec![1], other: None }]));
    assert_eq!(m.city_card(), None);

    let (mut m, _) = opened(question(1));
    press(&mut m, "3");
    assert_eq!(m.city_card_key("a", mods()), Key::Field);
    m.update(Action::FieldEdit { edit: Edit::Insert("a file".into()) });
    let other = Some("a file".to_string());
    assert_eq!(answers(press(&mut m, "enter")), Some(vec![Chosen { options: vec![], other }]));
}

/// Answered in the conversation, withdrawn, its agent ended or its city closed: the card goes, and answers
/// nothing. Only the user's own answer glows.
#[test]
fn the_card_closes_with_what_it_shows() {
    let (mut m, at) = opened(permission(1));
    m.update(Action::TalkKeys { on: true });
    assert_eq!((m.city_card(), m.mode()), (Some(CityCard { at, task: 1, keys: false }), Mode::Talk));
    let effects = m.update(Action::TalkAnswer { card: card(&m, 1), allow: true });
    assert!(effects.contains(&Effect::CityGlow { at, task: 1 }));
    assert_eq!(m.city_card(), None);

    let (mut m, _) = opened(permission(1));
    let withdrawn = events(&mut m, vec![Event::PermissionClosed { ticket: 1 }]);
    assert!(!withdrawn.iter().any(|e| matches!(e, Effect::CityGlow { .. })));
    assert_eq!(m.city_card(), None);

    let (mut m, _) = opened(permission(1));
    m.update(Action::AgentExited { task: Subject::Task(1) }.sent_by(Origin::System));
    assert_eq!(m.city_card(), None);

    let (mut m, at) = opened(permission(1));
    let At::Pane(pane) = at else { panic!("{at:?}") };
    assert_eq!(answered(&m.update(Action::Close { pane: Some(pane) })), []);
    assert_eq!(m.city_card(), None);
}

/// Another request behind the one answered shows next, as in the conversation; a stale ticket answers none.
#[test]
fn the_agents_next_request_shows_after_the_first() {
    let (mut m, at) = opened(permission(1));
    events(&mut m, vec![permission(2)]);
    assert_eq!(answered(&answer(&mut m, 2, true)), []);
    assert_eq!(answered(&answer(&mut m, 1, true)), [(1, true, None)]);
    assert_eq!(m.city_card(), Some(CityCard { at, task: 1, keys: true }));
    assert_eq!(answered(&answer(&mut m, 1, true)), []);
    assert_eq!(answered(&answer(&mut m, 2, false)), [(2, false, None)]);
}

/// A press on a card of the agent's run before, or of another agent, answers nothing: tickets start again at
/// each start, so the number may be the same.
#[test]
fn a_press_on_another_runs_or_agents_card_answers_nothing() {
    let (mut m, _) = opened(permission(1));
    let now = card(&m, 1);
    for card in [CardId { run: now.run + 1, ..now.clone() }, CardId { of: Subject::Task(2), ..now.clone() }] {
        for step in [CardStep::Answer { card: card.clone(), allow: true }, CardStep::Note { card }] {
            assert_eq!(m.update(Action::CityCard { step }), []);
        }
    }
    assert!(!m.chat(&Subject::Task(1)).unwrap().deny);
    assert_eq!(answered(&answer(&mut m, 1, true)), [(1, true, None)]);
}

/// A client, or the system, opens, answers and closes nothing, and takes no keys from it.
#[test]
fn only_the_user_opens_or_answers_the_card() {
    let (mut m, at) = beside_talk();
    events(&mut m, vec![Event::TurnStarted, permission(1)]);
    for origin in [Origin::Socket, Origin::System] {
        let open = Action::CityCard { step: CardStep::Open { at, task: 1 } };
        assert_eq!(m.refusal(&open, origin), Some(chat::USERS_ALONE));
        m.update(open.sent_by(origin));
        assert_eq!(m.city_card(), None);
    }
    let (mut m, at) = opened(permission(1));
    let steps = [
        CardStep::Answer { card: card(&m, 1), allow: true },
        CardStep::Note { card: card(&m, 1) },
        CardStep::Esc,
        CardStep::Close,
    ];
    for step in steps {
        assert_eq!(answered(&m.update(Action::CityCard { step }.sent_by(Origin::Socket))), []);
    }
    let other = m.panes.iter().find(|p| At::Pane(p.id) != at).map(|p| p.id).unwrap();
    m.update(Action::Focus { pane: other }.sent_by(Origin::Socket));
    assert_eq!(m.city_card(), Some(CityCard { at, task: 1, keys: true }));
}

/// ⌘J goes where it went, the keys in the conversation; its card shows in the city pane on show there as
/// well, for clicks. With no city pane, the conversation alone.
#[test]
fn next_needs_you_shows_the_card_in_the_city_too() {
    let (mut m, at) = beside_talk();
    events(&mut m, vec![Event::TurnStarted, permission(1)]);
    m.update(m.next_needs_you());
    let open = CityCard { at, task: 1, keys: false };
    assert_eq!((m.city_card(), m.mode()), (Some(open), Mode::Talk));
    let theirs = answered(&answer(&mut m, 1, true)).len();
    assert_eq!((theirs, m.city_card()), (1, None), "a click there answers it");

    // Its Deny's words are typed where the user pressed: never in both.
    let (mut m, _) = beside_talk();
    events(&mut m, vec![Event::TurnStarted, permission(1)]);
    m.update(m.next_needs_you());
    let card = card(&m, 1);
    step(&mut m, CardStep::Note { card });
    assert_eq!((m.mode(), m.field().map(|(of, _)| of)), (Mode::Card, Some("card")));
    assert!(!m.talk_typing());

    let (mut m, at) = beside_talk();
    let At::Pane(pane) = at else { panic!("{at:?}") };
    m.update(Action::Close { pane: Some(pane) });
    events(&mut m, vec![Event::TurnStarted, permission(1)]);
    m.update(m.next_needs_you());
    assert_eq!((m.city_card(), m.mode()), (None, Mode::Talk));
    assert!(!m.panes.iter().any(|p| p.kind == Kind::City));
}

/// Going on to the conversation closes the card and leaves the request waiting there.
#[test]
fn the_conversation_takes_over_from_the_card() {
    let (mut m, _) = opened(permission(1));
    m.update(Action::TaskTalk { id: 1 });
    m.update(Action::TalkKeys { on: true });
    assert_eq!((m.city_card(), m.mode()), (None, Mode::Talk));
    assert_eq!(m.chat(&Subject::Task(1)).unwrap().transcript.cards.len(), 1);
}

/// Right of the icon where there is room, else left, below or above; the icon out of its place, or no
/// side free, asks for a glide.
#[test]
fn the_card_goes_beside_its_agent_inside_its_place() {
    let (room, size) = ([1000., 600.], [300., 200.]);
    assert_eq!(beside([300., 250., 20., 20.], size, room), ([332., 160.], true));
    assert_eq!(beside([800., 250., 20., 20.], size, room), ([488., 160.], true));
    assert_eq!(beside([300., 10., 20., 20.], size, room), ([332., GAP], true), "kept below the top edge");
    let narrow = [340., 700.];
    assert_eq!(beside([160., 100., 20., 20.], size, narrow), ([20., 132.], true), "below");
    assert_eq!(beside([160., 600., 20., 20.], size, narrow), ([20., 388.], true), "above");
    assert!(!beside([-80., 250., 20., 20.], size, room).1, "out of the picture");
    let (at, clear) = beside([100., 100., 20., 20.], size, [200., 150.]);
    assert_eq!((at, clear), ([GAP, GAP], false), "larger than its place");
}

/// Where the glide puts the icon, the largest card fits right of it, in the least city too.
#[test]
fn the_glide_leaves_room_for_the_card() {
    for room in [[900., 700.], [crate::empty::CITY_LEAST.0, crate::empty::CITY_LEAST.1]] {
        let size = most(32., room);
        let at = stand(32., size, room);
        let icon = [at[0] * room[0] - 16., at[1] * room[1] - 16., 32., 32.];
        let ([x, _], clear) = beside(icon, size, room);
        assert!(clear && (x - icon[0] - 32. - GAP).abs() < 0.01, "{x} {icon:?} in {room:?}");
    }
}

/// A city pane too small to draw one shows no card, for a click or ⌘J; an open one closes as it shrinks.
#[test]
fn a_pane_too_small_for_its_city_shows_no_card() {
    let (mut m, at) = opened(permission(1));
    let At::Pane(pane) = at else { panic!("{at:?}") };
    m.update(Action::CitySmall { panes: vec![pane] }.sent_by(Origin::System));
    assert_eq!(m.city_card(), None);
    let go = Some(Action::TaskGo { id: Some(1) });
    assert_eq!(m.city_agent_click(at, true, Who::Task(1), Origin::User), go);
    m.update(m.next_needs_you());
    assert_eq!((m.city_card(), m.mode()), (None, Mode::Talk));
}

/// What takes the keyboard takes it from the card, never leaving a key to answer it; the palette and the key
/// reference give it back.
#[test]
fn the_card_gives_up_the_keyboard_and_gets_it_back() {
    let (mut m, at) = opened(permission(1));
    let card = |keys| Some(CityCard { at, task: 1, keys });
    m.talk_keys(false, &mut Vec::new());
    assert_eq!(m.city_card(), card(false));
    m.update(Action::CityCard { step: CardStep::Keys });
    assert_eq!((m.city_card(), m.mode()), (card(true), Mode::Card));
    for (open, close) in [(Action::PaletteOpen, Action::ClosePalette), (Action::ToggleKeys, Action::CloseKeys)] {
        m.update(open);
        assert_eq!(m.city_card(), card(false));
        m.update(close);
        assert_eq!((m.city_card(), m.mode()), (card(true), Mode::Card));
    }
}
