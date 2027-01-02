//! Ask's panel: what say anything (⌘⌘) hears, the wait for the dispatcher, its line
//! or proposal. A float panel over any app, on the display with the pointer: it never takes the
//! brings ottospace forward. Its Esc and ↵ are the window's; from another app it takes the
//! keyboard while it listens (`AskKeys::hold`), as Spotlight's, and gives it back after; a
//! proposal sends on ⌘↵ (`Model::ask_keys`); ⌘⌘ listens for more of it. In a test run the window draws
//! it: no panel opens on the user's screen. The words are drawn, never in the state.

use std::rc::Rc;

use gpui::{AnyElement, Context, Div, Window, div, prelude::*, px};
use ottospace_core::ax::Frame;
use ottospace_core::dictation::{Press, Target};
use ottospace_core::model::ask_bar::Offer;
use ottospace_core::model::ask_bar::{Step, USER};
use ottospace_core::tasks::TaskId;
use ottospace_core::{Action, Origin, theme};
use ottospace_mac::hotkey;

use crate::look::rgb;
use crate::{Mark, Marks, Workspace, float_panel, mark, ui};

/// The card's width.
const WIDTH: f32 = 520.;
/// Its height before it has drawn: one line.
const REST: f32 = 60.;
/// Its top, down the display: where a glance lands, clear of the menu bar.
const DOWN: f64 = 0.2;

/// Who has the keyboard, as the card says it, and the keys it takes then; none: it takes none.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct Keys {
    /// `here` (the card), `app` (the one in front), `pane` (a terminal of ours).
    at: &'static str,
    /// Asks, carries out what it holds, or makes an answer a task: `↵`, `⌘↵`.
    go: Option<&'static str>,
    /// Cancels, drops or closes: `esc`, `⌥esc`.
    close: Option<&'static str>,
}

/// How long a warm page may take to paint the card before the native one stands in: under it the two
/// would only flash one after the other.
const PAGE_WAIT: std::time::Duration = std::time::Duration::from_millis(250);

/// What the shell holds of the panel.
#[derive(Default)]
pub(crate) struct AskPanel {
    panel: float_panel::Panel,
    /// The display it opened on: it stays there while open.
    display: Option<Frame>,
    /// When a tick first saw it open; none: closed, or no tick yet.
    opened: Option<std::time::Instant>,
    /// What it drew last: drawn again when that changes.
    drawn: String,
    /// ⌘↵ held as a hot key; ⌥Esc too.
    send: bool,
    close: bool,
    /// Another app in front: the card says ⌘↵ and ⌥Esc, not ↵ and Esc.
    away: bool,
    /// The panel holds the keyboard, taken from this app (its pid; none: ottospace's).
    held: Option<Option<i32>>,
    /// It listened at the last tick (`AskKeys::hold`), and is to take the keyboard once it can.
    holding: bool,
    take: bool,
    /// ↵ (true) or Esc pressed in the panel, for the next tick: dispatched from the main window.
    pressed: Option<bool>,
    /// What the card's page was sent (the web build, `chat_page::ask_slip`); where it drew, kept until
    /// the push they measured is painted; its paints seen.
    pub(crate) page: std::cell::RefCell<crate::chat_page::Sent>,
    pub(crate) rects_due: Option<(u64, Vec<(String, [f32; 4])>)>,
    pub(crate) seq: u64,
    /// Each push's step since the drawn rects' (its serial: where the step changed), and the step of
    /// the rects drawn: the step a test reads is the one painted.
    pub(crate) steps: std::cell::RefCell<Vec<(u64, Option<&'static str>)>>,
    pub(crate) step_drawn: Option<&'static str>,
}

impl AskPanel {
    /// The panel's window, while open.
    pub(crate) fn panel_handle(&self) -> Option<gpui::AnyWindowHandle> {
        self.panel.handle()
    }
}

pub(crate) fn test_run() -> bool {
    std::env::var_os("OTTOSPACE_E2E").is_some()
}

impl Workspace {
    /// The card, by the ask's step (`Model::ask_step`): listening, asking, the proposal, the outcome
    /// under the words it answers; one width throughout. None while Ask is closed.
    fn ask_panel_card(&self, marks: &Marks, cx: &mut Context<Self>) -> Option<Div> {
        let step = self.model.ask_step()?;
        let muted = |text: String| div().text_xs().text_color(rgb(theme::MUTED)).child(text);
        let text = |text: String| div().text_sm().text_color(rgb(theme::TEXT)).child(text);
        let you_said = |words: Option<&str>| words.map(|words| muted(format!("You said: “{words}”")).truncate());
        let link = |id: &'static str, label: String, at: Option<Mark>, action: Action| {
            let link = div().id(id).relative().flex_none().px_1().cursor_pointer().text_xs();
            let link = link.text_color(rgb(theme::MUTED)).hover(|style| style.text_color(rgb(theme::TEXT)));
            // On the press, as the page's: the page may take the card's place before the release.
            link.child(label).children(at.map(|at| mark(marks, at))).on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(action.clone(), this.input, window, cx);
                    cx.notify();
                }),
            )
        };
        // Its buttons, each with the key that presses it now, as the page's.
        let (go, close) = self.ask_keys_now().map_or((None, None), |keys| (keys.go, keys.close));
        let keyed = |label: &str, key: Option<&str>| key.map_or(label.into(), |key| format!("{label} {key}"));
        let body = match step {
            Step::Listening => {
                let on = self.model.dictation.as_ref()?;
                let row = self.dictate_listening_row(on, false);
                let back = Action::AskBarKey { enter: false, chord: true };
                let foot = div().flex().items_center().gap_1().children(self.ask_hint().map(muted));
                let foot = foot.child(link("ask-cancel", keyed("Cancel", close), None, back));
                div().flex().flex_col().gap_1().child(row).child(foot)
            }
            // What it does, for how long, the words it has.
            Step::Asking { words, secs, said } => {
                let line = said.unwrap_or("Asking the dispatcher…").to_string();
                let (phase, next) = self.sweep.now(crate::dial::calm() || said.is_some()).unzip();
                let line = div().flex_1().text_sm().child(ui::shimmer(line, phase)).children(next);
                let secs = (secs > 0).then(|| muted(format!("{secs} s")));
                // Reply adds to it, as ⌘⌘; a task of the words is made with no answer.
                let ask = self.model.ask_slip().map_or(0, |slip| slip.id);
                let make = Action::AskBarOffer { ask, offer: Offer::Task };
                let make = link("ask-make", "Make it a task".into(), None, make);
                let reply = div().id("ask-reply").flex_none().px_1().cursor_pointer().text_xs().child("Reply ⌘⌘");
                let reply = reply.text_color(rgb(theme::MUTED)).hover(|style| style.text_color(rgb(theme::TEXT)));
                let reply = reply.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        // A client's click opens no microphone.
                        if this.input == Origin::User {
                            this.dictate_say(crate::now_ms(), window, cx);
                        }
                        cx.notify();
                    }),
                );
                let shut = link("ask-pill-close", "×".into(), Some(Mark::AskPillClose), Action::AskBarClose);
                let head = div().flex().items_center().gap_2().child(line).children(secs).child(shut);
                let cancel = link("ask-cancel", keyed("Cancel", close), None, Action::AskBarClose);
                let foot = div().flex().items_center().gap_1().child(reply).child(make).child(cancel);
                div().flex().flex_col().gap_1().child(head).children(you_said(Some(words))).child(foot)
            }
            Step::Proposal { words, decision } => {
                let shown = self.model.remote_say_shown(decision, USER);
                let (what, action) = self.model.ask_proposal_what(decision);
                let what = if matches!(action, "message" | "new_task" | "snooze" | "here") {
                    format!("{what}?")
                } else {
                    what
                };
                let keys = self.ask_hint().unwrap_or_default();
                let why = match self.model.ask_after_brief() {
                    true => "a brief was read, so it asks first",
                    false => "the dispatcher's words",
                };
                // A long one scrolls: the card stays on the display.
                let quoted = div()
                    .id("ask-quoted")
                    .max_h(px(280.))
                    .overflow_y_scroll()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(rgb(theme::BACKGROUND))
                    .text_sm()
                    .text_color(rgb(theme::TEXT))
                    .child(shown.text);
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(you_said(words))
                    .child(text(what))
                    .child(quoted)
                    .child(muted(format!("{keys} · {why}")))
                    .children(self.ask_life_line().map(muted))
            }
            Step::Outcome { words, said, here } => {
                let how = here.then(|| muted("Done here, no dispatcher".into()));
                let task = self.model.ask_slip().filter(|slip| slip.offers.contains(&"task")).map(|slip| {
                    let offer = Action::AskBarOffer { ask: slip.id, offer: Offer::Task };
                    link("ask-make", keyed("Make it a task", go), None, offer)
                });
                let close = link("ask-close", keyed("Close", close), None, Action::AskBarClose);
                let foot = div().flex().items_center().gap_1().children(task).child(close);
                let foot = foot.child(div().flex_1()).children(self.ask_life_line().map(muted));
                let body = div().flex().flex_col().gap_1().children(you_said(words)).child(text(said.to_string()));
                body.children(how).child(foot)
            }
        };
        let card = div().relative().w(px(WIDTH)).p_4().rounded_lg().bg(rgb(theme::RAISED));
        Some(card.border_1().border_color(rgb(theme::BORDER_STRONG)).child(mark(marks, Mark::AskPanel)).child(body))
    }

    /// Who has the keyboard while the card is up, and the keys it takes: ↵ and Esc in ottospace or
    /// while its panel holds the keyboard; ⌘↵ and ⌥Esc from another app, only while held.
    pub(crate) fn ask_keys_now(&self) -> Option<Keys> {
        let step = self.model.ask_step()?;
        let away = self.ask.away && self.ask.held.is_none();
        let at = match (away, self.model.ask_keys().escape) {
            (true, _) => "app",
            (false, true) => "here",
            (false, false) => "pane",
        };
        let go = match step {
            Step::Listening => {
                let closing = self.model.dictation.as_ref().is_some_and(|on| on.press == Press::Closing);
                if away { self.ask.send.then_some("⌘↵") } else { (!closing).then_some("↵") }
            }
            Step::Proposal { .. } if self.ask.away => self.ask.send.then_some("⌘↵"),
            Step::Proposal { .. } => self.model.ask_enter_sends().then_some("↵"),
            Step::Outcome { .. } if !away && self.model.ask_makes() => Some("↵"),
            Step::Asking { .. } | Step::Outcome { .. } => None,
        };
        Some(Keys { at, go, close: self.ask_close_key() })
    }

    /// The same, as the native card's line: `↵ start task · esc drop`.
    pub(crate) fn ask_hint(&self) -> Option<String> {
        let keys = self.ask_keys_now()?;
        let verb = self.model.ask_slip().map(|slip| slip.verb.to_lowercase()).unwrap_or_default();
        let (go, close) = match self.model.ask_step()? {
            Step::Proposal { .. } => (verb, keys.close),
            // Its other keys are in its buttons, as all of these steps'.
            Step::Listening => ("ask".to_string(), None),
            Step::Asking { .. } | Step::Outcome { .. } => return None,
        };
        let said = [keys.go.map(|key| format!("{key} {go}")), close.map(|key| format!("{key} drop"))];
        let said = said.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        (!said.is_empty()).then_some(said)
    }

    /// The key that closes the card now: Esc where the window takes it, else ⌥Esc while held.
    fn ask_close_key(&self) -> Option<&'static str> {
        match !self.ask.away && self.model.ask_keys().escape {
            true => Some("esc"),
            false => self.ask.close.then_some("⌥esc"),
        }
    }

    /// How long the card still shows, as the native card says it.
    fn ask_life_line(&self) -> Option<String> {
        let Some(life) = self.model.ask_life() else { return Some("stays until you close it".into()) };
        let what = if life.keeps { "moves to Needs you" } else { "closes" };
        Some(if life.paused { "paused".into() } else { format!("{what} in {} s", life.left) })
    }

    /// `card` telling the core when the user's pointer is over it: its time stands still.
    fn ask_hover(&self, card: impl IntoElement, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let hover = cx.listener(|this: &mut Self, over: &bool, window, cx| {
            // Said at each move of the pointer.
            if this.model.ask_pointed() == *over {
                return;
            }
            this.dispatch(Action::AskBarHover { over: *over }, this.input, window, cx);
            cx.notify();
        });
        div().id("ask-hover").relative().child(card).child(crate::toast::pointed(Rc::new(hover)))
    }

    /// A kept ask's task, in its conversation's place (`Model::ask_preamble`): the words, the
    /// dispatcher's step, its proposal with Send and Drop, what it did, the task it went on in.
    pub(crate) fn ask_preamble_view(&self, task: TaskId, cx: &mut Context<Self>) -> Option<Div> {
        let p = self.model.ask_preamble(task)?;
        let muted = |text: String| div().text_xs().text_color(rgb(theme::MUTED)).child(text);
        let text = |text: String| div().text_sm().text_color(rgb(theme::TEXT)).child(text);
        let answer = |send: bool| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                this.dispatch(Action::AskTaskAnswer { task, send }, this.input, window, cx);
                cx.notify();
            })
        };
        let (on_send, on_drop) = (answer(true), answer(false));
        // Its task would go to another machine: started on this one instead. A message: a new task instead.
        let other = match () {
            _ if p.here => {
                Some((Offer::Here, "ask-here", self.model.ask_stay_verb(), "On this Mac, in a new worktree"))
            }
            _ if p.new => Some((Offer::Task, "ask-new", "New task", "Your words, in a new worktree")),
            _ => None,
        };
        let other = self.model.ask_moved(task).zip(other).map(|(ask, (offer, id, label, tip))| {
            let on_other = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                this.dispatch(Action::AskBarOffer { ask, offer }, this.input, window, cx);
                cx.notify();
            });
            self.talk_button(id, label, tip).on_click(on_other)
        });
        let proposal = p.proposal.map(|line| {
            let send = self.talk_button("ask-send", "Send", "Carry it out as yours").on_click(on_send);
            let drop = self.talk_button("ask-drop", "Drop", "Send nothing").on_click(on_drop);
            // Buttons above the line: a long one never pushes them out of reach.
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().flex().gap_1().child(send).children(other).child(drop))
                .child(text(line))
        });
        let target = p.target.map(|(id, name)| {
            let open = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                this.dispatch(Action::TaskTalk { id }, this.input, window, cx);
                cx.notify();
            });
            self.talk_button("ask-target", &format!("Open {name} →"), "Its conversation").on_click(open)
        });
        let head =
            div().text_xs().font_weight(gpui::FontWeight::MEDIUM).text_color(rgb(theme::MUTED)).child("Dispatcher");
        let body = div().p_3().flex().flex_col().gap_2().child(head).child(muted(format!("You said: “{}”", p.words)));
        Some(body.children(p.answered.map(text)).children(proposal).children(p.outcome.map(text)).children(target))
    }

    /// In a test run: the card over the window's top, centred. Outside one the panel draws it.
    pub(crate) fn render_ask(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !test_run() {
            return None;
        }
        let at = |top: f32| div().absolute().top(px(top)).left_0().right_0().flex().justify_center();
        // The page's slip, once it painted the card (the web build); else the native card.
        if let Some(page) = self.ask_page_card(&self.marks, cx) {
            return Some(at(48. - crate::chat_page::ask_slip::ROOM).child(self.ask_hover(page, cx)));
        }
        if let Some(unseen) = self.ask_page_soon() {
            return Some(at(48.).child(unseen));
        }
        let card = self.ask_panel_card(&self.marks, cx)?.children(self.ask_page_unseen());
        Some(at(48.).child(self.ask_hover(card.occlude(), cx)))
    }

    /// Ask's card is drawn, for the user to see; a test run's window draws it at once.
    pub(crate) fn ask_seen(&self) -> bool {
        test_run() || self.ask.panel.drawn().is_some()
    }

    /// The page about to paint the card just opened (`PAGE_WAIT`), laid out unseen: nothing shows yet.
    fn ask_page_soon(&self) -> Option<AnyElement> {
        let soon = self.ask.opened.is_none_or(|at| at.elapsed() < PAGE_WAIT);
        self.ask_page_unseen().filter(|_| soon)
    }

    fn draw_ask_panel(&mut self, _: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let marks = self.ask.panel.marks.clone();
        marks.borrow_mut().clear();
        if let Some(page) = self.ask_page_card(&marks, cx) {
            return self.ask_hover(page, cx).into_any_element();
        }
        if let Some(unseen) = self.ask_page_soon() {
            return unseen;
        }
        let unseen = self.ask_page_unseen();
        let card = self.ask_panel_card(&marks, cx).map(|card| card.children(unseen));
        card.map_or_else(|| div().into_any_element(), |card| self.ask_hover(card, cx).into_any_element())
    }

    /// Each tick: the keyboard taken while Ask listens from another app, and given back after;
    /// Ask's ⌘↵ from another app, held only while it sends; then the panel opened, moved, drawn
    /// again or closed.
    pub(crate) fn ask_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        // In front the window's own keys reach it (`ask_key`); a test run takes none from the user.
        // Once the panel is key the window is no more, so away holds while it does.
        let away = !window.is_window_active() && !test_run();
        if away != std::mem::replace(&mut self.ask.away, away) {
            self.dispatch(Action::AskFront { front: !away }, Origin::System, window, cx);
        }
        self.ask.panel.keys = Some(Self::ask_panel_key);
        // Words and clicks go elsewhere unseen: an app's pane or a dialog has them, or other dictation runs.
        if self.model.ask_covered() {
            self.ask_elsewhere(Origin::User, window, cx);
        }
        // An answer's ↵ arms once it is painted, in front.
        let painted = match self.ask_page_shown() {
            true => self.ask.step_drawn == self.model.ask_slip().map(|slip| slip.step),
            false => !self.chat_page_on() || self.ask.opened.is_some_and(|at| at.elapsed() >= PAGE_WAIT),
        };
        let on = painted && !self.ask.away && self.model.ask_makes();
        if on != self.model.ask_drawn() {
            let at = on.then(crate::now_ms);
            self.dispatch(Action::AskBarDrawn { at }, Origin::System, window, cx);
        }
        if let Some(enter) = self.ask.pressed.take() {
            self.dispatch(Action::AskBarKey { enter, chord: false }, Origin::User, window, cx);
        }
        let handoff = self.ask.take || self.ask.held.is_some() || self.model.ask_keys().hold;
        let handle = self.ask.panel.handle().filter(|_| handoff);
        let view = handle.and_then(|handle| handle.update(cx, |_, w, _| crate::ns_view(w)).ok()).flatten();
        // Its keyboard gone since (the user clicked another app): nothing to give back.
        // SAFETY: GPUI's own view of a live window, on the main thread.
        if view.is_some_and(|view| !unsafe { ottospace_mac::window::is_key(view) }) {
            self.ask.held = None;
        }
        let hold = self.model.ask_keys().hold;
        // Taken only as it starts listening from another app, never from one the user goes to
        // meanwhile; once its panel is open.
        if hold && !self.ask.holding {
            self.ask.take = self.ask.away;
        }
        self.ask.holding = hold;
        self.ask.take &= hold && self.ask.away;
        if let Some(view) = view.filter(|_| self.ask.take && self.ask.held.is_none()) {
            self.ask.take = false;
            // SAFETY: as above.
            self.ask.held = Some(unsafe { ottospace_mac::window::take_keys(view) });
        }
        // ↵ still held: given back once it is up, its repeats swallowed meanwhile.
        if self.ask.held.is_some()
            && !(hold && self.ask.away)
            && !ottospace_mac::window::return_down()
            && let Some(pid) = self.ask.held.take()
        {
            self.keys_back(view, pid);
        }
        let keys = self.model.ask_keys();
        let want = (keys.send || keys.hold) && self.ask.away;
        // Not held (another app's): tried again next tick.
        if want != self.ask.send && hotkey::ask_send(want) {
            self.ask.send = want;
        }
        if hotkey::take_ask_send() {
            self.dispatch(Action::AskBarKey { enter: true, chord: true }, Origin::User, window, cx);
        }
        // ⌥Esc wherever Esc does not reach the card: another app in front, or a terminal of ours.
        let keys = self.model.ask_keys();
        let want = keys.dismiss && (self.ask.away || !keys.escape) && !test_run();
        if want != self.ask.close && hotkey::ask_close(want) {
            self.ask.close = want;
        }
        if hotkey::take_ask_close() {
            self.dispatch(Action::AskBarKey { enter: false, chord: true }, Origin::User, window, cx);
        }
        self.ask_page_sync();
        let open = self.model.ask_bar().is_some();
        let waited = |at: Option<std::time::Instant>| at.is_some_and(|at| at.elapsed() >= PAGE_WAIT);
        self.ask.opened = self.ask.opened.filter(|_| open).or_else(|| open.then(std::time::Instant::now));
        // The page took too long: the native card, in the window of a test run.
        if waited(self.ask.opened) && !self.ask_page_shown() && self.chat_page_on() && test_run() {
            cx.notify();
        }
        if test_run() {
            return;
        }
        if !open {
            self.ask.display = None;
        } else if self.ask.display.is_none() {
            let at = ottospace_mac::wheel::pointer();
            let inside = |f: &&Frame| f.x <= at.x && at.x < f.x + f.w && f.y <= at.y && at.y < f.y + f.h;
            let frames: Vec<Frame> = self.model.displays().iter().map(|display| display.frame).collect();
            self.ask.display = frames.iter().find(inside).or(frames.first()).copied();
        }
        let height = self.ask.panel.marks.borrow().get(&Mark::AskPanel).map_or(REST, |b| f32::from(b.size.height));
        // The page's slip: its box's size, as it painted it.
        let page = self.ask_page_box();
        let (w, height) = page.map_or((WIDTH, height), |[_, _, w, h]| (w, h));
        // The page's box has room round the card for its glow: the card's own top stays where it was.
        let down = if page.is_some() { f64::from(crate::chat_page::ask_slip::ROOM) } else { 0. };
        let want = self.ask.display.filter(|_| open).map(|d| {
            let w = f64::from(w);
            Frame::new(d.x + (d.w - w) / 2., d.y + d.h * DOWN - down, w, f64::from(height))
        });
        // The meter moves while it listens: drawn each tick then.
        let listening = self.model.dictation.as_ref().is_some_and(|on| on.target == Target::Ask);
        let drawn = if open && !listening {
            format!(
                "{:?}{:?}{:?}{page:?}{}",
                self.model.ask_step(),
                self.ask_keys_now(),
                self.model.ask_life(),
                waited(self.ask.opened)
            )
        } else {
            String::new()
        };
        let redraw = listening || drawn != self.ask.drawn;
        self.ask.drawn = drawn;
        let slot: float_panel::Slot = |ws, _| &mut ws.ask.panel;
        self.ask.panel.sync(want, redraw, 0, Self::draw_ask_panel, slot, cx);
    }

    /// Esc or ↵ in ottospace's window, while Ask's panel takes it: true, and it goes no further.
    /// A client's key is refused by the core, so it goes on to the terminal.
    pub(crate) fn ask_key(&mut self, key: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.input != Origin::User {
            return false;
        }
        let Some(enter) = self.ask_taken(key) else { return false };
        self.dispatch(Action::AskBarKey { enter, chord: false }, self.input, window, cx);
        true
    }

    /// The user typed or clicked elsewhere with the card up: ↵ is that place's from here on.
    pub(crate) fn ask_elsewhere(&mut self, by: Origin, window: &Window, cx: &mut Context<Self>) {
        if by == Origin::User && self.model.ask_elsewhere_due() {
            self.dispatch(Action::AskBarElsewhere, by, window, cx);
        }
    }

    /// ↵ (true) or Esc, if Ask's panel takes that key now.
    fn ask_taken(&self, key: &str) -> Option<bool> {
        let keys = self.model.ask_keys();
        match key {
            "enter" if keys.enter => Some(true),
            "escape" if keys.escape => Some(false),
            _ => None,
        }
    }

    /// Esc or ↵ in the panel while it holds the keyboard: the user's, sent on the next tick.
    fn ask_panel_key(&mut self, key: &str, _: &mut Window, _: &mut Context<Self>) -> bool {
        // Only while it listens: a ↵ held on, once a proposal is armed, sends nothing.
        if !self.model.ask_keys().hold {
            return false;
        }
        let Some(enter) = self.ask_taken(key) else { return false };
        // The first wins: an Esc then a ↵ before the next tick still cancels.
        self.ask.pressed.get_or_insert(enter);
        // Held on as the keyboard goes back to ottospace's window: it reaches nothing there.
        self.dictate_card_spent = true;
        ottospace_mac::wake::post();
        true
    }

    /// Test runs only: where the panel's card is drawn, while Ask is open. Never its words.
    pub(crate) fn ask_rects(&self) -> Option<serde_json::Value> {
        self.model.ask_bar().filter(|_| test_run())?;
        let marks = self.marks.borrow();
        let (panel, close) = (marks.get(&Mark::AskPanel).copied(), marks.get(&Mark::AskPillClose).copied());
        let slip = self.ask_page_rects();
        // The page's ×, while it draws the card.
        let close =
            if slip["shown"] == true { slip["close"].clone() } else { serde_json::json!(close.map(crate::rect)) };
        Some(serde_json::json!({ "panel": panel.map(crate::rect), "close": close, "slip": slip }))
    }
}
