//! Snooze and ✓ Done in the shell: the header's buttons and the quiet offer under the last reply.
//! What each shows and does is the core's (`ottospace_core::model::finish`); a click is
//! dispatched as whoever made it.

use gpui::{AnyView, Context, Div, MouseButton, Stateful, Window, div, prelude::*, rgb};
use ottospace_core::talk::Subject;
use ottospace_core::tasks::TaskId;
use ottospace_core::{Action, theme};

use crate::{Tooltip, Workspace};

/// Done's green: never mistaken for Snooze.
pub(crate) const DONE: u32 = 0x34c38f;
/// Snooze's tooltip: what it does, and when the task is back.
pub(crate) const SNOOZE_TIP: &str = "Keep working; back when it needs you";
/// Its tooltip: the chat goes on; `account_switch` runs again (`ja` picks the account).
const RESTART_TIP: &str = "Same chat, new process: your account_switch picks the account";

impl Workspace {
    /// Snooze, then ✓ Done, at the header's right, as the core says for its agent now.
    pub(crate) fn finish_buttons(&self, subject: &Subject, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let (Some(buttons), Some(id)) = (self.model.finish(subject), subject.task()) else { return Vec::new() };
        let mut out = Vec::new();
        if buttons.snooze {
            let snooze = self.talk_action("talk-snooze", "Snooze", SNOOZE_TIP);
            out.push(snooze.on_click(cx.listener(move |this, _, window, cx| this.snooze(id, window, cx))));
        }
        if buttons.done {
            let done =
                self.talk_action_bare("talk-done", "✓ Done").tooltip(Self::done_tip(id, cx)).text_color(rgb(DONE));
            out.push(done.on_click(cx.listener(move |this, _, window, cx| this.done(id, window, cx))));
        }
        out
    }

    /// "Got what you needed? Snooze · ✓ Done" under the last reply, while the core offers it: the
    /// header's buttons, in its order. After a turn the account's limit refused, "Hit a usage
    /// limit · Try another account" first: the session in a new process (`TalkRestart`).
    pub(crate) fn done_offer_line(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<Div> {
        let restart = self.model.restart_offered(subject);
        let id = subject.task().filter(|_| self.model.done_offered(subject));
        if id.is_none() && !restart {
            return None;
        }
        let link = |name: &'static str, text: &'static str, color: u32| {
            div()
                .id(name)
                .relative()
                .cursor_pointer()
                .text_color(rgb(color))
                .hover(|s| s.underline())
                .child(text)
                .child(self.controls.mark(format!("talk:{name}")))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let line = div().flex().items_center().gap_2().text_xs().text_color(rgb(theme::MUTED));
        let line = match restart {
            true => {
                let tip = |_: &mut Window, cx: &mut gpui::App| AnyView::from(cx.new(|_| Tooltip(RESTART_TIP.into())));
                let again = link("offer-restart", "Try another account", theme::PRIMARY).tooltip(tip).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.dispatch(Action::TalkRestart, this.input, window, cx);
                        cx.notify();
                    }),
                );
                line.child("Hit a usage limit").child("·").child(again)
            }
            false => line.child("Got what you needed?"),
        };
        let (Some(id), Some(buttons)) = (id, self.model.finish(subject)) else { return Some(line) };
        let line = if restart { line.child("·") } else { line };
        let done = link("offer-done", "✓ Done", DONE)
            .tooltip(Self::done_tip(id, cx))
            .on_click(cx.listener(move |this, _, window, cx| this.done(id, window, cx)));
        Some(match buttons.snooze {
            true => {
                let snooze = link("offer-snooze", "Snooze", theme::MUTED)
                    .on_click(cx.listener(move |this, _, window, cx| this.snooze(id, window, cx)));
                line.child(snooze).child("·").child(done)
            }
            false => line.child(done),
        })
    }

    /// Done's tip, made as it shows: where each terminal is now first, so it never says a
    /// worktree is kept for a terminal that left it (Done tells them again too).
    fn done_tip(id: TaskId, cx: &Context<Self>) -> impl Fn(&mut Window, &mut gpui::App) -> AnyView + 'static {
        let this = cx.entity().downgrade();
        move |_, cx| {
            let tip = this.update(cx, |this, _| {
                this.tell_terminals();
                this.model.done_tip(id)
            });
            AnyView::from(cx.new(|_| Tooltip(tip.unwrap_or_default().into())))
        }
    }

    /// Done, as whoever acts: a client's is refused, and told why. The core is told first where
    /// each terminal is now (one in the task's own worktree keeps it) and what each runs: a
    /// workspace Done closes asks first if one runs something.
    pub(crate) fn done(&mut self, id: TaskId, window: &Window, cx: &mut Context<Self>) {
        // Its six seconds of Undo count from now, not from the last tick.
        self.dispatch(Action::Tick { now: crate::now_ms() }, ottospace_core::Origin::System, window, cx);
        self.tell_terminals();
        let running = self.running();
        self.dispatch(Action::TaskDoneAsked { id, running }, self.input, window, cx);
        cx.notify();
    }

    pub(crate) fn snooze(&mut self, id: TaskId, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::TaskAwait { id }, self.input, window, cx);
        cx.notify();
    }

    /// The local day's start, when it turns: what Done today counts from.
    pub(crate) fn tell_day(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = crate::now_ms();
        let day = crate::day_start(now);
        if self.told_day != day {
            self.told_day = day;
            self.dispatch(Action::LocalDay { day }, ottospace_core::Origin::System, window, cx);
            // The ISO week of the local date: the week's focus is this week's.
            let week = ottospace_core::focus::iso_week(crate::local_days(now));
            self.dispatch(Action::SetWeek { week }, ottospace_core::Origin::System, window, cx);
        }
    }

    /// The header's buttons and the offer, for the state: what shows and where (null: not drawn).
    pub(crate) fn finish_snapshot(&self, subject: &Subject) -> serde_json::Value {
        let rect = |name: &str| self.controls.bounds(&format!("talk:{name}")).map(crate::rect);
        let buttons = self.model.finish(subject);
        serde_json::json!({
            "done": buttons.is_some_and(|b| b.done),
            "snooze": buttons.is_some_and(|b| b.snooze),
            "offered": self.model.done_offered(subject),
            "restart": self.model.restart_offered(subject),
            // Done's tip: what Done does with the task's worktree.
            "tip": subject.task().map(|id| self.model.done_tip(id)),
            "rects": {
                "done": rect("talk-done"),
                "snooze": rect("talk-snooze"),
                "offer_done": rect("offer-done"),
                "offer_snooze": rect("offer-snooze"),
                "offer_restart": rect("offer-restart"),
            },
        })
    }
}
