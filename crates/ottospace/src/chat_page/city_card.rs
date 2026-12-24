//! A waiting agent's card beside it in a code city (`ottospace_core::model::city_card`): the
//! conversation page's own card, drawn alone by a page of its own under a native header. It holds
//! nothing: it draws the front card of the task's chat, and its clicks and keys are the core's to judge.

use gpui::KeyDownEvent;
use ottospace_core::keys::Mods;
use ottospace_core::model::chat::Key;
use ottospace_core::model::city::At;
use ottospace_core::model::city_card::{CardStep, CityCard, beside, most};
use ottospace_core::motion::Anim;
use ottospace_core::tasks::TaskId;

use super::*;
use crate::motion::Clock;

/// The page's key: each message it sends names it.
const KEY: &str = "city";
/// Its widest, its header's height, and the page's tallest: a longer card scrolls in itself.
const WIDTH: f32 = 420.;
const HEADER: f32 = 32.;
const TALLEST: f32 = 520.;
/// Its border.
const EDGE: f32 = 1.;
/// How long the answered agent's building glows.
const GLOW: std::time::Duration = std::time::Duration::from_millis(900);

/// What the shell keeps of the open card.
#[derive(Default)]
pub(crate) struct CityPage {
    pub(crate) page: std::cell::RefCell<Sent>,
    /// The card the page was told of last; none while none is open.
    of: std::cell::Cell<Option<(At, TaskId)>>,
    /// Where the page drew its card, until the push it measured is painted.
    rects_due: Option<(u64, Vec<(String, [f32; 4])>)>,
    /// The card its camera was moved for: once an opening, so the user's own move stays.
    glided: Option<(At, TaskId)>,
    /// The building glowing, its answer just given.
    glow: std::cell::RefCell<Option<(At, TaskId, Clock)>>,
    /// The glows played, for a test run.
    pub(crate) glows: usize,
}

/// The whole card's size, the page's part of it `page`.
fn framed([w, h]: [f32; 2]) -> [f32; 2] {
    [w + 2. * EDGE, h + HEADER + 2. * EDGE]
}

impl Workspace {
    /// The page's size in the city at `at`, once that is laid out.
    fn city_card_size(&self, at: At) -> Option<[f32; 2]> {
        let [w, h] = most(crate::city::ICON, self.city_place(at)?);
        Some([w.min(WIDTH) - 2. * EDGE, (h - HEADER - 2. * EDGE).min(TALLEST)])
    }

    /// The page warm while an agent on show waits (its card opens at once), painting while one is open.
    pub(crate) fn city_card_sync(&mut self) {
        let card = self.model.city_card();
        if card.is_none() {
            self.city_card.glided = None;
        }
        let open = card.is_some() || self.city_waits();
        let size = card.and_then(|card| self.city_card_size(card.at)).map(|[w, h]| (w as i32, h as i32));
        self.web.chat_sync(ChatHost::City, self.chat_page_on() && open, card.is_some(), size);
        self.city_card_push();
    }

    /// The page told what the card shows now; nothing while it has not loaded.
    fn city_card_push(&self) {
        let Some((card, chat)) = self.model.city_card().zip(self.model.city_card_chat()) else {
            // Closed: the next one shows once it is painted, never this one's picture.
            self.city_card.of.set(None);
            return;
        };
        let subject = Subject::Task(card.task);
        let of = (card.at, card.task);
        let draft = |field: &ottospace_core::edit::Field, on| chat_page::Draft {
            keys: card.keys && on,
            ..self.page_draft(field, false)
        };
        let mut view = View { card: self.chat_page_card(&subject, true, false), ..Default::default() };
        if let Some(note) = view.card.as_mut().and_then(|card| card.note.as_mut()) {
            note.keys = card.keys;
        }
        view.ask = chat_page::ask_view(chat, &draft);
        if let Some(ask) = &mut view.ask {
            ask.proof = chat_page::card_shelf(&self.model, card.task);
        }
        let card_json = serde_json::to_value(&view.card).unwrap_or(Value::Null);
        let mut ask_json = serde_json::to_value(&view.ask).unwrap_or(Value::Null);
        if let Some(ask) = &view.ask {
            if let Some(((context, asked), _)) = self.asked(&subject, ask.ticket, ask.tab) {
                (ask_json["context"], ask_json["asked"]) = (context, asked);
            }
            // Esc closes this card; in the conversation, whose keys ⌘J leaves on, it declines.
            if card.keys {
                ask_json["hint"] = ask.hint.replace("esc decline", "esc close").into();
            }
        }
        let text = format!("{card_json}{ask_json}");
        let mut sent = self.city_card.page.borrow_mut();
        let opened = self.city_card.of.get() != Some(of);
        if !sent.ready || (sent.card == text && !opened) {
            return;
        }
        self.city_card.of.set(Some(of));
        let reset = sent.key != KEY || opened;
        sent.serial += 1;
        // Another card: shown once the page paints it.
        if reset {
            sent.rects.clear();
            (sent.began, sent.fitted) = (sent.serial, false);
        }
        let ticket = chat.transcript.cards.front().map(|card| card.ticket);
        // Shown in full, it is another picture: Allow waits for that one's paint (`city_card_drawn`).
        let whole = |view: Option<&View>| view.and_then(|view| view.card.as_ref()).map(|card| card.expanded);
        let fuller = whole(sent.view.as_ref()) != whole(Some(&view));
        if reset || fuller || sent.asked.map(|(ticket, _)| ticket) != ticket {
            sent.asked = ticket.map(|ticket| (ticket, sent.serial));
        }
        let calm = crate::dial::calm();
        let mut patch = json!({
            "key": KEY, "revision": 0, "reset": reset, "serial": sent.serial, "order": [], "rows": {},
            "working": null, "still": calm, "clear": true, "calm": calm, "dropped": 0, "clicks": 0,
            "card": card_json, "ask": ask_json, "foot": { "chips": [], "images": [] },
        });
        let screenshot = ottospace_core::evidence::Kind::Screenshot;
        let tiles = view.ask.iter().filter_map(|ask| ask.proof.as_ref()).flat_map(|shelf| &shelf.tiles);
        let shots = tiles.filter(|tile| tile.kind == screenshot);
        let pictures = shots.flat_map(|tile| tile.before.into_iter().chain([tile.n])).collect();
        if let Some(thumbs) = new_proof_thumbs(&mut sent.proof_thumbs, &self.model, card.task, pictures) {
            patch["proof_thumbs"] = thumbs;
        }
        (sent.card, sent.key, sent.view) = (text, KEY.into(), Some(view));
        drop(sent);
        self.web.chat_run(ChatHost::City, &format!("window.chat({patch})"));
        self.web.chat_frame(ChatHost::City);
    }

    /// The card's box in its page, once the page painted it since it opened.
    fn city_card_box(&self) -> Option<[f32; 4]> {
        self.model.city_card()?;
        let shown = self.web.chat_open(ChatHost::City) && self.page_shown(ChatHost::City);
        let sent = self.city_card.page.borrow();
        sent.rect("talk:chat-card").or(sent.rect("talk:chat-ask")).filter(|_| shown)
    }

    /// The page painted the request waiting first: a key may answer it.
    pub(crate) fn city_card_drawn(&self) -> bool {
        let front = self.model.city_card_chat().and_then(|chat| chat.transcript.cards.front());
        let Some((card, front)) = self.model.city_card().zip(front) else { return false };
        let sent = self.city_card.page.borrow();
        // Tickets are each agent's own: another task's may be the same number.
        let told = self.city_card.of.get() == Some((card.at, card.task))
            && sent
                .view
                .as_ref()
                .and_then(|view| view.card.as_ref())
                .is_none_or(|told| told.expanded == front.expanded);
        told && sent.asked_painted(Some(front.ticket)) && {
            drop(sent);
            self.city_card_box().is_some()
        }
    }

    /// The card over the city at `at`, beside its agent's icon; the page unseen until it painted.
    pub(crate) fn city_card_body(&self, at: At, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = self.model.city_card().filter(|card| card.at == at)?;
        let [width, tallest] = self.city_card_size(at)?;
        let page = |x: f32, y: f32, painted| {
            let page = self.web.chat_body(ChatHost::City, painted)?;
            Some(div().absolute().left(px(-x)).top(px(-y)).w(px(width)).h(px(tallest)).child(page))
        };
        let Some([x, y, w, h]) = self.city_card_box() else {
            // Laid out at its size, so its first picture is not a stretched one.
            return Some(page(0., 0., false)?.into_any_element());
        };
        let size = framed([w, h]);
        let [across, down] = self.city_place(at)?;
        // Its agent off the picture: in the middle, until the camera is there.
        let icon = self.city_icon(at, card.task).unwrap_or([(across - w) / 2., down / 2., 0., 0.]);
        let ([left, top], _) = beside(icon, size, [across, down]);
        let body =
            self.page_pointer(div().id("city-card-page"), ChatHost::City, cx).size_full().child(page(x, y, true)?);
        let border = if card.keys { theme::NEEDS_YOU } else { theme::BORDER_STRONG };
        Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(size[0]))
                .h(px(size[1]))
                .flex()
                .flex_col()
                .rounded(px(theme::RADIUS_MD))
                .border_1()
                .border_color(crate::look::rgb(border))
                .bg(crate::look::rgb(theme::RAISED))
                .shadow_lg()
                .overflow_hidden()
                .occlude()
                // A press gives it the keyboard, none on the city under it; the wheel scrolls the card.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        if this.input == Origin::User && !card.keys {
                            this.dispatch(Action::CityCard { step: CardStep::Keys }, Origin::User, window, cx);
                        }
                        cx.stop_propagation();
                    }),
                )
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .child(crate::mark(&self.marks, crate::Mark::CityCard))
                .child(self.city_card_header(card, cx))
                .child(div().relative().w_full().h(px(h)).overflow_hidden().child(body))
                .child(self.page_input("card", None, None, false, cx))
                .into_any_element(),
        )
    }

    /// A click may open a card: its page can draw one. One whose renderer crashed opens again.
    pub(crate) fn city_card_opens(&self) -> bool {
        let stop = self.web.chat_stopped(ChatHost::City);
        let opens = self.chat_page_on() && stop.is_none_or(|stop| stop.reloads());
        if opens && stop.is_some() {
            self.page_open_again(ChatHost::City);
        }
        opens
    }

    /// On to the card's conversation, the keyboard in it.
    pub(crate) fn city_card_talk(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(card) = self.model.city_card() else { return };
        self.dispatch(Action::TaskTalk { id: card.task }, self.input, window, cx);
        self.dispatch(Action::TalkKeys { on: true }, self.input, window, cx);
    }

    /// Whose card it is, the way on to its conversation, and ×.
    fn city_card_header(&self, card: CityCard, cx: &mut Context<Self>) -> gpui::Div {
        let task = self.model.tasks.live(card.task);
        let name = task.map(|task| task.shown_name(self.model.briefing().names).to_string()).unwrap_or_default();
        let open = crate::ui::Button::Ghost(crate::ui::Face::Label("Open conversation".into()));
        let open = crate::ui::button("city-card-open", open, crate::ui::State::Rest)
            .child(self.controls.mark("city-card:open"))
            .on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.city_card_talk(window, cx)));
        let icon = gpui::svg().path("icons/dismiss.svg").size(px(12.)).text_color(crate::look::rgb(theme::MUTED));
        let close = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
            this.dispatch(Action::CityCard { step: CardStep::Close }, this.input, window, cx);
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(theme::SPACE_2))
            .h(px(HEADER))
            .px(px(theme::SPACE_2))
            .text_size(px(theme::TEXT_SM))
            .text_color(crate::look::rgb(theme::TEXT))
            .children(self.task_badge(card.task, 18.))
            .child(div().flex_1().min_w_0().child(crate::cut_text(name)))
            .child(open.flex_none())
            .child(
                self.icon_button("city-card:close".into(), "Close (esc): it waits still", icon, close, cx).flex_none(),
            )
    }

    /// The camera goes to the card's agent once an opening, if the card has no room beside it there:
    /// after the page said its size, and the city is drawn.
    pub(crate) fn city_card_glide(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(card) = self.model.city_card() else { return };
        let of = (card.at, card.task);
        if self.city_card.glided == Some(of) {
            return;
        }
        let Some(([.., w, h], [across, down])) = self.city_card_box().zip(self.city_place(card.at)) else { return };
        let size = framed([w, h]);
        let clear = |icon| beside(icon, size, [across, down]).1;
        if self.city_icon(card.at, card.task).is_some_and(clear) || self.city_go(card.at, card.task, size, window, cx) {
            self.city_card.glided = Some(of);
        }
    }

    /// What the card's page said: where it drew, and the user's clicks, each read against what it shows.
    pub(crate) fn city_card_heard(&mut self, window: &Window, cx: &mut Context<Self>) {
        for (message, at) in self.web.chat_take(ChatHost::City) {
            if chat_page::ask(&message, &View::default(), "") == Ok(Ask::Ready) {
                *self.city_card.page.borrow_mut() = Sent { ready: true, ..Default::default() };
                let shown = self.model.city_card().is_some();
                self.web.chat_run(ChatHost::City, &format!("window.__shown = {shown}"));
                self.theme_page(ChatHost::City);
                continue;
            }
            self.city_card_push();
            let mut sent = self.city_card.page.borrow_mut();
            let empty = View::default();
            let asked = chat_page::ask(&message, sent.view.as_ref().unwrap_or(&empty), KEY);
            let seen = serde_json::from_str::<Value>(&message).ok().and_then(|m| m["seen"].as_u64()).unwrap_or(0);
            // Where it drew a card closed since: dropped.
            if matches!(asked, Ok(Ask::Controls(_))) && seen < sent.began {
                continue;
            }
            sent.said = Some(at);
            drop(sent);
            if let Ok(Ask::Moving(on)) = asked {
                self.web.chat_moving(ChatHost::City, on);
                continue;
            }
            let Some(task) = self.model.city_card().map(|card| card.task) else { continue };
            let step = match asked {
                Ok(Ask::Controls(rects)) => {
                    self.city_card.rects_due = Some((seen, rects));
                    None
                }
                Ok(Ask::Drew(serial)) => {
                    self.page_drew(ChatHost::City, serial);
                    let painted = self.city_card.page.borrow().painted;
                    // Its paint may have come first, and an idle page paints no other.
                    if self.city_card.rects_due.as_ref().is_some_and(|(seen, _)| *seen > painted) {
                        self.web.chat_repaint(ChatHost::City);
                    }
                    None
                }
                // On the card painted alone: a click on one gone is for nothing.
                Ok(Ask::Card { ticket, act }) if self.city_card_drawn() => {
                    CardStep::of(&card_action(ticket, act), ticket)
                }
                Ok(Ask::Question { ticket, act }) if self.city_card_drawn() => Some(CardStep::Ask { ticket, act }),
                // A piece of proof, a link in the question: as the conversation's page.
                Ok(ask @ (Ask::Proof(_) | Ask::QuestionLink { .. })) => {
                    let subject = Subject::Task(task);
                    self.with_origin(Origin::User, |this| {
                        this.chat_page_asked(ChatHost::City, &subject, ask, window, cx)
                    });
                    None
                }
                Ok(_) => None,
                Err(why) => {
                    log::warn!("the city's card asked what it may not: {why}");
                    None
                }
            };
            if let Some(step) = step {
                self.dispatch(Action::CityCard { step }, Origin::User, window, cx);
            }
        }
        self.page_shown(ChatHost::City);
        let painted = self.city_card.page.borrow().painted;
        if let Some((_, rects)) = self.city_card.rects_due.take_if(|(serial, _)| *serial <= painted) {
            self.city_card.page.borrow_mut().rects = rects;
        }
        self.city_card_push();
        self.web.chat_frame(ChatHost::City);
        self.city_card_glide(window, cx);
    }

    /// A key while the card has the keyboard. Only on a request the page painted.
    pub(crate) fn city_card_press(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let (key, mods): (&str, Mods) = (&event.keystroke.key, crate::mods(event.keystroke.modifiers));
        let held = event.is_held || ottospace_mac::window::key_repeating();
        let closes = |action: &Action| matches!(action, Action::CityCard { step: CardStep::Esc });
        match self.model.city_card_key(key, mods) {
            Key::Pass => return,
            // Held: one answer, never the next request's too, and one step back. An arrow goes on.
            Key::Act(_) if held && !matches!(key, "up" | "down" | "left" | "right") => {}
            Key::Act(action) if closes(&action) || self.city_card_drawn() => {
                drop(self.dispatch(action, self.input, window, cx));
            }
            Key::Newline if self.city_card_drawn() => {
                let edit = Edit::Replace { range: None, text: "\n".into() };
                self.dispatch(Action::FieldEdit { edit }, self.input, window, cx);
            }
            // Typed text comes by the input method; an editing key is the field's.
            Key::Field if self.city_card_drawn() && !self.field_key(event, window, cx) => return,
            _ => {}
        }
        cx.stop_propagation();
    }

    /// The user answered `task`: its building glows once; none under Reduce Motion.
    pub(crate) fn city_card_glow(&mut self, at: At, task: TaskId) {
        let pane = if let At::Pane(pane) = at { Some(pane) } else { None };
        let mut clock = Clock::new(Anim::CityGlow, pane, GLOW);
        clock.begin(std::time::Instant::now());
        self.city_card.glows += usize::from(!crate::dial::calm());
        *self.city_card.glow.borrow_mut() = Some((at, task, clock));
    }

    /// How far through its glow a task's building in the city at `at` is; its picture asks for the frames.
    pub(crate) fn city_glow(&self, at: At) -> Option<(TaskId, f32)> {
        let mut glow = self.city_card.glow.borrow_mut();
        let (_, task, clock) = glow.as_mut().filter(|(of, ..)| *of == at)?;
        let played = clock.step(std::time::Instant::now(), crate::dial::calm()).map(|t| (*task, t));
        if played.is_none() {
            *glow = None;
        }
        played
    }

    /// Test runs only: whose card is open, whether it has the keyboard, what it shows and where it and
    /// its controls are drawn (window points, null until painted). Never a word of it.
    pub(crate) fn city_card_state(&self) -> Option<Value> {
        let card = self.model.city_card()?;
        let chat = self.model.city_card_chat()?;
        let front = chat.transcript.cards.front()?;
        let at = self.marks.borrow().get(&crate::Mark::CityCard).copied().filter(|_| self.city_card_drawn());
        let page = self.city_card_box();
        let mut controls = serde_json::Map::new();
        if let (Some(at), Some([x, y, ..])) = (at, page) {
            let (left, top) = (f32::from(at.origin.x) - x, f32::from(at.origin.y) + HEADER - y);
            for (name, [x, y, w, h]) in &self.city_card.page.borrow().rects {
                let name = name.strip_prefix("talk:").unwrap_or(name);
                controls.insert(name.into(), json!([left + x, top + y, w, h]));
            }
        }
        Some(json!({
            "task": card.task,
            "keys": card.keys,
            "kind": if front.ask.is_some() { "question" } else { "permission" },
            "note": chat.deny.then(|| chat.note.text().chars().count()),
            "rect": at.map(crate::rect),
            "controls": controls,
        }))
    }
}
