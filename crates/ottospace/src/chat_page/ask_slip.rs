//! Ask's card as the conversation page's slip (the web build): the page's document in
//! its slip mode (`drawSlip`), drawn in Ask's float panel over any app, or in the window in a test
//! run. It draws the core's `Model::ask_slip`; its Send, Drop, Background and × are the user's clicks, checked
//! again by the core (`AskBarAnswer`, `AskBarLater`, `AskBarClose`). The keys stay Ask's (`ask_panel.rs`): the page
//! never has them. Kept warm while Chromium runs; until it painted the card since Ask opened, the native
//! card draws it.

use ottospace_core::chat_page::SlipAct;
use ottospace_core::model::ask_bar::Step;

use super::*;
use crate::{Mark, Marks, mark};

/// The slip page's key: each message it sends names it.
const KEY: &str = "ask";
/// The room round the card in its box, for its glow and confetti (`.slip-wrap`'s padding).
pub(crate) const ROOM: f32 = 20.;
/// The page's size: the card's width and its room, and taller than its tallest. The panel shows the slip's box
/// alone (`ask-slip`), so a step's new height never resizes the page.
const PAGE_WIDTH: f32 = 560.;
const PAGE_HEIGHT: f32 = 640.;

impl Workspace {
    /// The page warm, painting while Ask is open; told what changed.
    pub(crate) fn ask_page_sync(&mut self) {
        let size = Some((PAGE_WIDTH as i32, PAGE_HEIGHT as i32));
        let open = self.chat_page_on() && !super::page_held();
        self.web.chat_sync(ChatHost::Ask, open, self.model.ask_bar().is_some(), size);
        self.ask_page_push();
    }

    /// The page told what the card shows now, at once; nothing while it has not loaded.
    fn ask_page_push(&self) {
        if !self.chat_page_on() {
            return;
        }
        let slip = self.model.ask_slip();
        // The meter's five bars and its time, while it listens: draw-only, never in the state.
        let listening = slip.as_ref().is_some_and(|slip| slip.step == "listening");
        let meter = self.dictate_meter().filter(|_| listening);
        let lit = meter.as_ref().map(|(_, level)| (level.clamp(0., 1.) * 5.).ceil() as u8);
        let loading = self.model.dictation.as_ref().filter(|_| listening).and_then(|on| self.dictate_loading(on));
        let body = json!({
            "slip": slip, "keys": self.ask_keys_now(), "meter": lit, "clock": meter.map(|(t, _)| t), "loading": loading,
        });
        let text = body.to_string();
        let mut sent = self.ask.page.borrow_mut();
        if !sent.ready || sent.foot == text {
            return;
        }
        let reset = sent.key != KEY;
        sent.serial += 1;
        // Opened: shown once the page paints it, never a card of the last ask. A step after keeps the
        // page's last picture until its next paint: no flash of the native card between steps.
        let was_open = sent.view.as_ref().is_some_and(|view| view.slip.is_some());
        if reset || (slip.is_some() && !was_open) {
            sent.rects.clear();
            (sent.began, sent.fitted) = (sent.serial, false);
            self.ask.steps.borrow_mut().clear();
        }
        let step = slip.as_ref().map(|slip| slip.step);
        let mut steps = self.ask.steps.borrow_mut();
        if steps.last().is_none_or(|(_, last)| *last != step) {
            steps.push((sent.serial, step));
        }
        drop(steps);
        let calm = crate::dial::calm();
        let patch = json!({
            "key": KEY,
            "revision": 0,
            "reset": reset,
            "serial": sent.serial,
            "order": [],
            "rows": {},
            "working": null,
            "still": calm,
            "clear": true,
            "calm": calm,
            "dropped": 0,
            "clicks": 0,
            "slip": body,
        });
        sent.foot = text;
        sent.key = KEY.into();
        sent.view = Some(View { slip, ..Default::default() });
        drop(sent);
        self.web.chat_run(ChatHost::Ask, &format!("window.chat({patch})"));
        self.web.chat_frame(ChatHost::Ask);
    }

    /// The page painted the card since Ask opened, and said where: it shows in place of the native one.
    pub(crate) fn ask_page_shown(&self) -> bool {
        self.chat_page_on()
            && self.model.ask_bar().is_some()
            && self.web.chat_open(ChatHost::Ask)
            && self.page_shown(ChatHost::Ask)
            && self.ask.page.borrow().rect("ask-slip").is_some()
    }

    /// The slip's box, from the page's top-left, while it shows.
    pub(crate) fn ask_page_box(&self) -> Option<[f32; 4]> {
        self.ask_page_shown().then(|| self.ask.page.borrow().rect("ask-slip")).flatten()
    }

    /// The slip as the page painted it: its box alone, at its size, the pointer the page's. None
    /// until it painted the card since Ask opened: the native card shows meanwhile.
    pub(crate) fn ask_page_card(&self, marks: &Marks, cx: &mut Context<Self>) -> Option<AnyElement> {
        let [x, y, w, h] = self.ask_page_box()?;
        let page = self.web.chat_body(ChatHost::Ask, true)?;
        let page = div().absolute().left(px(-x)).top(px(-y)).w(px(PAGE_WIDTH)).h(px(PAGE_HEIGHT)).child(page);
        let body = self.page_pointer(div().id("ask-page"), ChatHost::Ask, cx).size_full().child(page);
        let card = div().relative().w(px(w)).h(px(h)).overflow_hidden().child(body);
        // The page's clicks are its own, as in the float panel (a window of its own): in a test run's
        // window none reaches the workspace under it (its × would fold the drawer too).
        let card = card.occlude();
        Some(card.child(mark(marks, Mark::AskPanel)).into_any_element())
    }

    /// The page laid out unseen under the native card, until it painted: Chromium paints at its size,
    /// so the swap is its picture, never a stretched one.
    pub(crate) fn ask_page_unseen(&self) -> Option<AnyElement> {
        let open = self.chat_page_on() && self.model.ask_bar().is_some() && self.ask.page.borrow().ready;
        let page = self.web.chat_body(ChatHost::Ask, false).filter(|_| open && !self.ask_page_shown())?;
        Some(div().absolute().top_0().left_0().w(px(PAGE_WIDTH)).h(px(PAGE_HEIGHT)).child(page).into_any_element())
    }

    /// What the slip page said since the last look: where it drew, and the user's clicks, each read
    /// against what it shows. A new paint draws the panel again.
    pub(crate) fn ask_page_heard(&mut self, window: &Window, cx: &mut Context<Self>) {
        for (message, at) in self.web.chat_take(ChatHost::Ask) {
            if chat_page::ask(&message, &View::default(), "") == Ok(Ask::Ready) {
                *self.ask.page.borrow_mut() = Sent { ready: true, ..Default::default() };
                (self.ask.steps.get_mut().clear(), self.ask.step_drawn = None);
                let shown = self.model.ask_bar().is_some();
                self.web.chat_run(ChatHost::Ask, &format!("window.__shown = {shown}"));
                self.theme_page(ChatHost::Ask);
                continue;
            }
            self.ask_page_push();
            let mut sent = self.ask.page.borrow_mut();
            let empty = View::default();
            let asked = chat_page::ask(&message, sent.view.as_ref().unwrap_or(&empty), KEY);
            // Where it drew a card since closed, or a push before Ask opened: dropped.
            let seen = serde_json::from_str::<Value>(&message).ok().and_then(|m| m["seen"].as_u64());
            if matches!(asked, Ok(Ask::Controls(_))) && seen.is_none_or(|n| n < sent.began) {
                continue;
            }
            sent.said = Some(at);
            drop(sent);
            match asked {
                // Kept until the push they measured is painted: the panel's size and its picture agree.
                Ok(Ask::Controls(rects)) => self.ask.rects_due = Some((seen.unwrap_or_default(), rects)),
                Ok(Ask::Drew(serial)) => {
                    self.page_drew(ChatHost::Ask, serial);
                    // Its paint may have come first, and an idle page paints no other: one more, so
                    // the rects it measured apply.
                    let painted = self.ask.page.borrow().painted;
                    if self.ask.rects_due.as_ref().is_some_and(|(seen, _)| *seen > painted) {
                        self.web.chat_repaint(ChatHost::Ask);
                    }
                }
                Ok(Ask::Moving(on)) => self.web.chat_moving(ChatHost::Ask, on),
                // The user's click, on the card painted, checked again by the core: a click on an old
                // step's picture (an old ×, as ⌘⌘ listens again) is for a card gone. A line opened as the
                // answer came is that ask's still: the page keeps it open.
                Ok(Ask::Slip { ask, act })
                    if self.ask_page_shown()
                        && self.model.ask_slip().is_some_and(|s| {
                            s.id == ask && (act == SlipAct::Read || Some(s.step) == self.ask.step_drawn)
                        }) =>
                {
                    // Shown in ottospace: it comes forward, as the user asked from wherever they are.
                    if act == SlipAct::Offer(ottospace_core::model::ask_bar::Offer::Open)
                        && !crate::ask_panel::test_run()
                    {
                        cx.activate(true);
                    }
                    if act == SlipAct::Reply {
                        self.dictate_say(crate::now_ms(), window, cx);
                        continue;
                    }
                    let action = match act {
                        SlipAct::Send => Action::AskBarAnswer { ask, send: true },
                        SlipAct::Drop => Action::AskBarAnswer { ask, send: false },
                        SlipAct::Read => Action::AskBarRead { ask },
                        SlipAct::Close => Action::AskBarClose,
                        // Listening, Esc goes back to what it was said over; else it closes the card.
                        SlipAct::Esc if self.model.ask_step() == Some(Step::Listening) => {
                            Action::AskBarKey { enter: false, chord: true }
                        }
                        SlipAct::Esc => Action::AskBarClose,
                        SlipAct::Later => Action::AskBarLater,
                        SlipAct::Offer(offer) => Action::AskBarOffer { ask, offer },
                        SlipAct::Reply => continue,
                    };
                    self.dispatch(action, Origin::User, window, cx);
                }
                Ok(_) => {}
                Err(why) => log::warn!("Ask's page asked what it may not: {why}"),
            }
        }
        self.page_shown(ChatHost::Ask);
        let painted = self.ask.page.borrow().painted;
        if let Some((seen, rects)) = self.ask.rects_due.take_if(|(serial, _)| *serial <= painted) {
            self.ask.page.borrow_mut().rects = rects;
            // The step those rects drew; the ones before it are done with.
            let mut steps = self.ask.steps.borrow_mut();
            let at = steps.iter().rposition(|(serial, _)| *serial <= seen).unwrap_or_default();
            steps.drain(..at);
            self.ask.step_drawn = steps.first().and_then(|(_, step)| *step);
        }
        self.ask_page_push();
        self.web.chat_frame(ChatHost::Ask);
        // Its new picture: the panel, a window of its own, draws it.
        let seq = self.web.chat_seq(ChatHost::Ask);
        if std::mem::replace(&mut self.ask.seq, seq) != seq
            && let Some(handle) = self.ask.panel_handle()
        {
            cx.defer(move |cx| drop(handle.update(cx, |_, window, _| window.refresh())));
        }
    }

    /// Test runs only: whether the page draws the card, its step, and where its box (`box`), lines and
    /// controls are, by name (`heard`, `line:0`, `send`, `drop`, `close`), in window
    /// points. Never words.
    pub(crate) fn ask_page_rects(&self) -> Value {
        // Not while the window's last frame still has the native card there, narrower: its place is not the slip's.
        let drawn = self.marks.borrow().get(&Mark::AskPanel).map(|b| f32::from(b.size.width));
        let fits = self.ask_page_box().zip(drawn).is_some_and(|([_, _, w, _], drawn)| (w - drawn).abs() < 1.);
        let shown = self.ask_page_shown() && fits;
        let mut out = serde_json::Map::new();
        out.insert("shown".into(), json!(shown));
        out.insert("step".into(), json!(self.ask.step_drawn.filter(|_| shown)));
        let origin = self.marks.borrow().get(&Mark::AskPanel).map(|b| [f32::from(b.origin.x), f32::from(b.origin.y)]);
        if let (true, Some([ox, oy]), Some([bx, by, ..])) = (shown, origin, self.ask_page_box()) {
            for (name, [x, y, w, h]) in &self.ask.page.borrow().rects {
                let part = name.strip_prefix("ask-slip:").unwrap_or("box");
                out.insert(part.into(), json!([ox + x - bx, oy + y - by, w, h]));
            }
        }
        Value::Object(out)
    }
}
