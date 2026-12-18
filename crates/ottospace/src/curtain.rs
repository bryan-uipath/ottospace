//! The Curtain, drawn (`curtain` flag, `docs/ai/curtain/proposals.md`): ottospace's window covered
//! while the person is away. Their keys and clicks open its prompt and ask macOS for Touch ID or
//! the password; the answer, the system's, lifts it. A test run asks macOS nothing: it counts the
//! asks (`counts.auth_asks`) and answers with `auth_answer`.

use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, px, rgb};
use ottospace_core::curtain::Curtain;
use ottospace_core::{Action, Origin, theme};

use crate::{Workspace, now_ms};

/// The system's answers, from LocalAuthentication's thread to the loop.
pub struct Answers {
    /// Each answer with the `since` of the Curtain it was asked for.
    send: Sender<(u64, bool)>,
    take: Receiver<(u64, bool)>,
    /// Asks made (`counts.auth_asks`).
    pub asks: u64,
}

impl Default for Answers {
    fn default() -> Self {
        let (send, take) = channel();
        Self { send, take, asks: 0 }
    }
}

impl Workspace {
    /// `Effect::CurtainAsk`: macOS asks for Touch ID or the password. A test run only counts it.
    pub(crate) fn curtain_ask(&mut self, since: u64) {
        self.curtain.asks += 1;
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            return;
        }
        let send = self.curtain.send.clone();
        ottospace_mac::auth::ask("lift the Curtain", move |ok| {
            let _ = send.send((since, ok));
            ottospace_mac::wake::post();
        });
    }

    /// The system's answers come to the core as the system's.
    pub(crate) fn take_curtain_answers(&mut self, window: &Window, cx: &mut Context<Self>) {
        let answers: Vec<(u64, bool)> = self.curtain.take.try_iter().collect();
        for (since, ok) in answers {
            self.curtain_answered(since, ok, window, cx);
        }
    }

    /// An answer to the ask out: `auth_answer` in a test run, else LocalAuthentication's.
    pub(crate) fn curtain_answered(&mut self, since: u64, ok: bool, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::CurtainAnswer { since, ok }, Origin::System, window, cx);
        cx.notify();
    }

    /// While it is up every key is the curtain's: it opens the prompt, and reaches no pane.
    pub(crate) fn curtain_intercepts(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.model.curtain.is_none() {
            return false;
        }
        self.dispatch(Action::CurtainStir { now: now_ms() }, self.input, window, cx);
        cx.notify();
        true
    }

    /// Over the whole window: opaque, the agents' counts (never a title), and while a key or
    /// click asked, Touch ID's prompt. A click anywhere opens it; nothing under it gets one.
    pub(crate) fn render_curtain(&self, curtain: &Curtain, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let counts = self.model.agents().text(false);
        let prompt = curtain.prompt(now_ms());
        let line = |text: String, color: u32| div().text_size(px(theme::TEXT_SM)).text_color(rgb(color)).child(text);
        let curtain = div()
            .id("curtain")
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgb(0x0b0c0e))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(theme::SPACE_3))
            .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                this.dispatch(Action::CurtainStir { now: now_ms() }, this.input, window, cx);
                cx.stop_propagation();
                cx.notify();
            }))
            .child(line(counts, theme::MUTED))
            .children(prompt.then(|| {
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(theme::BORDER_STRONG))
                    .text_size(px(theme::TEXT_SM))
                    .text_color(rgb(theme::TEXT))
                    .child("Touch ID or your password lifts the Curtain")
            }));
        // After every other deferred element (a picker's list, a dropdown): nothing draws over it.
        gpui::deferred(curtain).with_priority(1)
    }
}
