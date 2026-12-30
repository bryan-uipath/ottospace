//! Snooze and ✓ Done in the shell: the header's buttons; under the last reply, a usage limit's way on.
//! What each shows and does is the core's (`ottospace_core::model::finish`); a click is
//! dispatched as whoever made it.

use gpui::{
    AnyElement, AnyView, Context, Div, MouseButton, SharedString, Stateful, Window, div, prelude::*, px, relative,
};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::talk::Subject;
use ottospace_core::tasks::TaskId;
use ottospace_core::{Action, theme};

use crate::look::rgb;
use crate::{PaneId, Tooltip, Workspace, ui};

/// Done's green: never mistaken for Snooze.
pub(crate) const DONE: theme::Token = theme::Token::Seal;
/// The header's ⋯.
pub(crate) const MORE_TIP: &str = "Rename, brief another agent, project, priority";
/// The priority button's.
pub(crate) const PRIORITY_TIP: &str = "Priority: Tasks sorts by it";
/// Snooze's tooltip: what it does, and when the task is back.
pub(crate) const SNOOZE_TIP: &str = "Keep working; back when it needs you, or at a time";
/// Cancel's: a task never started.
pub(crate) const CANCEL_TIP: &str = "Off the list, never started";
/// Its label: ▾, it opens a menu of how long.
pub(crate) const SNOOZE: &str = "Snooze ▾";
/// The priority button's label: `P3 ▾`.
pub(crate) fn priority_label(priority: u8) -> String {
    format!("P{priority} ▾")
}

/// A resume's time, local: `16:41`, or `Mon 16 Nov 16:41` past today (a weekly window's).
pub(crate) fn resume_time(at: u64) -> String {
    use ottospace_core::calendar::{clock, day_name};
    let (now, offset) = (crate::now_ms(), crate::calendar::zone_offset(at));
    let today = day_name(now, crate::calendar::zone_offset(now)) == day_name(at, offset);
    match today {
        true => clock(at, offset),
        false => format!("{} {}", day_name(at, offset), clock(at, offset)),
    }
}

impl Workspace {
    /// A done task's pane, its conversation not shown: what was done, and Undo.
    pub(crate) fn done_body(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let task = self.model.tasks.get(self.model.done_pane(pane)?)?;
        let title = task.shown_name(self.model.briefing().names).to_string();
        let id = format!("done-undo:{pane}");
        let undo = ui::button(SharedString::from(id.clone()), ui::Button::Secondary("Undo".into()), ui::State::Rest)
            .child(self.controls.mark(id))
            // Not the pane's press: it opens the conversation, the button gone from under the click.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::DoneBack { pane }, this.input, window, cx);
            }));
        let line = div().max_w_full().px_4().truncate().text_sm().text_color(rgb(theme::TEXT)).child(title);
        let done = div().text_sm().text_color(rgb(DONE)).child("Done");
        // Under the pane's middle, clear of the seal's ✓ that plays there; higher in a short pane.
        let gap = |d: Div| d.flex_shrink().min_h_0();
        let above = div().size_full().flex().flex_col().items_center();
        let above = above.child(gap(div().h(relative(0.5)))).child(gap(div().h(px(crate::seal::GROUND))));
        let body = div().flex_none().max_w_full().flex().flex_col().items_center().gap_2();
        Some(above.child(body.child(done).child(line).child(undo)).into_any_element())
    }

    /// Its priority, Snooze, or Cancel, then ✓ Done, at the header's right, as the core says for its agent now.
    pub(crate) fn finish_buttons(&self, subject: &Subject, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let (Some(buttons), Some(id)) = (self.model.finish(subject), subject.task()) else { return Vec::new() };
        let mut out = Vec::new();
        if let Some(task) = self.model.tasks.get(id) {
            let priority = self.talk_action("talk-priority", &priority_label(task.priority), PRIORITY_TIP);
            let click =
                cx.listener(move |this, _, window, cx| this.open_row_menu(MenuOf::HeadPriority(id), false, window, cx));
            out.push(priority.on_click(click));
        }
        if buttons.snooze {
            let snooze = self.talk_action("talk-snooze", SNOOZE, SNOOZE_TIP);
            out.push(snooze.on_click(cx.listener(move |this, _, window, cx| this.snooze(id, window, cx))));
        }
        if buttons.cancel {
            let cancel = self.talk_action("talk-cancel", "Cancel", CANCEL_TIP);
            // As its row's.
            let click = cx.listener(move |this, _, window, cx| this.click_row_button("task-dismiss", id, window, cx));
            out.push(cancel.on_click(click));
        }
        if buttons.done {
            let done =
                self.talk_action_bare("talk-done", "✓ Done").tooltip(Self::done_tip(id, cx)).text_color(rgb(DONE));
            // While the page loads, on the press: the page may take the header's place before the release.
            out.push(if self.drawer.page.borrow().loading() {
                done.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.done(id, window, cx)
                    }),
                )
            } else {
                done.on_click(cx.listener(move |this, _, window, cx| this.done(id, window, cx)))
            });
        }
        let more = self.talk_action("talk-more", "⋯", MORE_TIP);
        out.push(
            more.on_click(
                cx.listener(move |this, _, window, cx| this.open_row_menu(MenuOf::Task(id), false, window, cx)),
            ),
        );
        out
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
        // Its times (1 hour, tomorrow) count from now, not from the last tick.
        self.dispatch(Action::Tick { now: crate::now_ms() }, ottospace_core::Origin::System, window, cx);
        self.open_row_menu(MenuOf::Snooze(id), false, window, cx);
    }

    /// Whether the disk is nearly full, as it changes: a call's members are then told not to build.
    pub(crate) fn tell_disk(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((free, _)) = self.status_usage.disk else { return };
        let low = free < ottospace_core::call::LOW_DISK;
        if low != self.model.low_disk() {
            self.dispatch(Action::DiskLow { low }, ottospace_core::Origin::System, window, cx);
        }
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

    /// The header's buttons and the restart line, for the state: what shows and where (null: not drawn).
    pub(crate) fn finish_snapshot(&self, subject: &Subject) -> serde_json::Value {
        let rect = |name: &str| self.controls.bounds(&format!("talk:{name}")).map(crate::rect);
        let buttons = self.model.finish(subject);
        serde_json::json!({
            "done": buttons.is_some_and(|b| b.done),
            "snooze": buttons.is_some_and(|b| b.snooze),
            "cancel": buttons.is_some_and(|b| b.cancel),
            "restart": self.model.restart_offered(subject),
            // Limited with no `account_switch`: the line says how to set it.
            "unset": self.model.restart_unset(subject),
            // "Resume at …" shows: when the window resets (ms since 1970).
            "resume": self.model.resume_offered(subject),
            // A resume chosen: when it sends `continue`.
            "resuming": self.model.resuming(subject),
            // Done's tip: what Done does with the task's worktree.
            "tip": subject.task().map(|id| self.model.done_tip(id)),
            "rects": {
                "done": rect("talk-done"),
                "snooze": rect("talk-snooze"),
                "cancel": rect("talk-cancel"),
                "offer_restart": rect("offer-restart"),
                "offer_resume": rect("offer-resume"),
                "offer_resume_cancel": rect("offer-resume-cancel"),
            },
        })
    }
}
