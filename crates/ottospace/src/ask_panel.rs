//! Ask's panel (`ask` flag): what say anything (⌘⌘) hears, the wait for the dispatcher, its line
//! or proposal. A float panel over any app, on the display with the pointer: it never takes the
//! keyboard nor brings ottospace forward, but its Esc and ↵ while it takes them
//! (`Model::ask_keys`), as hot keys from another app. In a test run the window draws it: no panel
//! opens on the user's screen. The words are drawn, never in the state.

use gpui::{AnyElement, Context, Div, Window, div, prelude::*, px, rgb};
use ottospace_core::ax::Frame;
use ottospace_core::dictation::{Press, Target};
use ottospace_core::model::ask_bar::USER;
use ottospace_core::{Action, Origin, theme};
use ottospace_mac::hotkey;

use crate::{Mark, Marks, Workspace, float_panel, mark};

/// The card's width.
const WIDTH: f32 = 520.;
/// Its height before it has drawn: one line.
const REST: f32 = 60.;
/// Its top, down the display: where a glance lands, clear of the menu bar.
const DOWN: f64 = 0.2;

/// What the shell holds of the panel.
#[derive(Default)]
pub(crate) struct AskPanel {
    panel: float_panel::Panel,
    /// The display it opened on: it stays there while open.
    display: Option<Frame>,
    /// What it drew last: drawn again when that changes.
    drawn: String,
    /// The hot keys held: Esc, ↵.
    keys: [bool; 2],
}

fn test_run() -> bool {
    std::env::var_os("OTTOSPACE_E2E").is_some()
}

impl Workspace {
    /// The card: listening, waiting, the proposal, or the line. None while Ask is closed.
    fn ask_panel_card(&self, marks: &Marks) -> Option<Div> {
        let bar = self.model.ask_bar()?;
        let muted = |text: String| div().text_xs().text_color(rgb(theme::MUTED)).child(text);
        let text = |text: String| div().text_sm().text_color(rgb(theme::TEXT)).child(text);
        let listening = self.model.dictation.as_ref().filter(|on| on.target == Target::Ask);
        let body = if let Some(on) = listening {
            let closing = on.press == Press::Closing;
            let dot = div().flex_none().size(px(8.)).rounded_full().bg(rgb(theme::RECORDING));
            let label = div().flex_none().text_xs().text_color(rgb(theme::RECORDING));
            let label = label.child(if closing { "Finishing" } else { "Listening" });
            let words = div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .justify_end()
                .gap_1()
                .whitespace_nowrap()
                .text_sm()
                .child(div().flex_none().text_color(rgb(theme::TEXT)).child(on.settled().to_string()))
                .child(div().flex_none().italic().text_color(rgb(theme::MUTED)).child(on.volatile().to_string()));
            let ears = self.dictate_ears_view().filter(|_| !closing);
            let row = div().flex().items_center().gap_2().child(dot).child(label).children(ears).child(words);
            let hint = (!closing).then(|| muted("↵ or ⌘⌘ ask · esc drop".into()));
            div().flex().flex_col().gap_1().child(row).children(hint)
        } else if let Some(decision) = &bar.proposal {
            let shown = self.model.remote_say_shown(decision, USER);
            let title = shown.title.unwrap_or_default();
            let (what, key) = match shown.action {
                "message" => (format!("Send to {title}?"), "↵ send"),
                "new_task" => (format!("New task: {title}?"), "↵ file"),
                "snooze" => (format!("Snooze {title}?"), "↵ snooze"),
                other => (other.to_string(), "↵ do it"),
            };
            let quoted = div()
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
                .child(text(what))
                .child(quoted)
                .child(muted(format!("{key} · esc drop · the dispatcher's words")))
        } else if bar.waiting() {
            let asked = bar.asked_words().map(|words| muted(format!("“{words}”")));
            let line = bar.said.clone().unwrap_or_else(|| "Asking the dispatcher…".into());
            div().flex().flex_col().gap_1().children(asked).child(text(line)).child(muted("esc drop".into()))
        } else {
            div().child(text(bar.said.clone()?))
        };
        let card = div().relative().w(px(WIDTH)).p_3().rounded_md().bg(rgb(theme::RAISED));
        Some(card.border_1().border_color(rgb(theme::BORDER_STRONG)).child(mark(marks, Mark::AskPanel)).child(body))
    }

    /// In a test run: the card over the window's top, centred. Outside one the panel draws it.
    pub(crate) fn render_ask(&self) -> Option<Div> {
        let card = self.ask_panel_card(&self.marks).filter(|_| test_run())?;
        Some(div().absolute().top(px(48.)).left_0().right_0().flex().justify_center().child(card.occlude()))
    }

    fn draw_ask_panel(&mut self, _: usize, _: &mut Window, _: &mut Context<Self>) -> AnyElement {
        let marks = self.ask.panel.marks.clone();
        marks.borrow_mut().clear();
        self.ask_panel_card(&marks).map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
    }

    /// Each tick: Ask's keys from another app, held only while it takes them, then the panel
    /// opened, moved, drawn again or closed.
    pub(crate) fn ask_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let keys = self.model.ask_keys();
        // In front the window's own keys reach it (`ask_key`); a test run takes none from the user.
        let away = !window.is_window_active() && !test_run();
        let wanted = [keys.escape && away, keys.enter && away];
        if wanted != self.ask.keys {
            hotkey::ask_keys(wanted);
            self.ask.keys = wanted;
        }
        if let Some(enter) = hotkey::take_ask_key() {
            self.dispatch(Action::AskBarKey { enter }, Origin::User, window, cx);
        }
        if test_run() {
            return;
        }
        let open = self.model.ask_bar().is_some();
        if !open {
            self.ask.display = None;
        } else if self.ask.display.is_none() {
            let at = ottospace_mac::wheel::pointer();
            let inside = |f: &&Frame| f.x <= at.x && at.x < f.x + f.w && f.y <= at.y && at.y < f.y + f.h;
            let frames: Vec<Frame> = self.model.displays().iter().map(|display| display.frame).collect();
            self.ask.display = frames.iter().find(inside).or(frames.first()).copied();
        }
        let height = self.ask.panel.marks.borrow().get(&Mark::AskPanel).map_or(REST, |b| f32::from(b.size.height));
        let want = self.ask.display.filter(|_| open).map(|d| {
            let w = f64::from(WIDTH);
            Frame::new(d.x + (d.w - w) / 2., d.y + d.h * DOWN, w, f64::from(height))
        });
        // The meter moves while it listens: drawn each tick then.
        let listening = self.model.dictation.as_ref().is_some_and(|on| on.target == Target::Ask);
        let drawn = format!("{:?}{:?}", self.model.ask_bar(), self.model.dictation.as_ref().map(|on| on.words()));
        let redraw = listening || drawn != self.ask.drawn;
        self.ask.drawn = drawn;
        let slot: float_panel::Slot = |ws, _| &mut ws.ask.panel;
        self.ask.panel.sync(want, redraw, 0, Self::draw_ask_panel, slot, cx);
    }

    /// Esc or ↵ in ottospace's window, while Ask's panel takes it: true, and it goes no further.
    pub(crate) fn ask_key(&mut self, key: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        let keys = self.model.ask_keys();
        let enter = match key {
            "enter" if keys.enter => true,
            "escape" if keys.escape => false,
            _ => return false,
        };
        self.dispatch(Action::AskBarKey { enter }, self.input, window, cx);
        true
    }

    /// Test runs only: where the panel's card is drawn, while Ask is open. Never its words.
    pub(crate) fn ask_rects(&self) -> Option<serde_json::Value> {
        self.model.ask_bar().filter(|_| test_run())?;
        let panel = self.marks.borrow().get(&Mark::AskPanel).copied().map(crate::rect);
        Some(serde_json::json!({ "panel": panel }))
    }
}
