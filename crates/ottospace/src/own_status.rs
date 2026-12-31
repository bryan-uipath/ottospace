//! The status bar's items that `config.ts` gives (`ottospace_core::model::own_status`), in the shell: read by bun as they
//! fall due while the bar is on show (`config_ts.rs`), each drawn in a place whose width never changes.

use gpui::{AnyView, Context, Div, Stateful, Window, div, prelude::*, px, svg};
use ottospace_core::model::config_ts::Step;
use ottospace_core::model::own_status::{Icon, LOCKED_MS, MOST, Place, Tone};
use ottospace_core::{Action, Axis, Origin, theme};

use crate::look::rgb;
use crate::status_bar::{GAP, ICON, width};
use crate::{Tooltip, Workspace, cut_text, loop_ms, now_ms, rect};

fn icon_of(icon: Icon) -> &'static str {
    match icon {
        Icon::Check => "icons/run-done.svg",
        Icon::X => "icons/dismiss.svg",
        Icon::Warning => "icons/run-critical.svg",
        Icon::Clock => "icons/routines.svg",
        Icon::Robot => "icons/robot.svg",
        Icon::Web => "icons/tool-web.svg",
    }
}

/// The control of the item at `at`: its title is the user's words, and controls are in the state.
fn control(at: usize) -> String {
    format!("status:item-{at}")
}

/// A place's width in points: its digits, and an icon's room whether or not it has one now.
fn place_width(place: &Place, window: &Window) -> f32 {
    width(window, &"0".repeat(place.own.chars.into())) + ICON
}

impl Workspace {
    /// Reads the item due next, while the bar is on show and the Mac is neither locked nor just awake.
    pub(crate) fn tick_status_items(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        let from = self.config_ts.looks.look(now, loop_ms());
        self.config_ts.items_at = None;
        let Some((at, id)) = self.model.item_next(self.status_fit.get().items_hidden, now) else { return };
        let (at, id) = (at.max(from), id.to_string());
        // SAFETY: GPUI's own view, on the main thread.
        if !crate::ns_view(window).is_some_and(|view| unsafe { ottospace_mac::window::visible(view) }) {
            // The frame that shows it again wakes the loop.
            return;
        }
        if at > now {
            self.config_ts.items_at = Some(at);
        } else if ottospace_mac::window::screen_locked() {
            self.config_ts.looks.wait(now + LOCKED_MS);
            self.config_ts.items_at = Some(now + LOCKED_MS);
        } else {
            self.dispatch(Action::ConfigTs(Step::ItemRead { id }), Origin::System, window, cx);
        }
    }

    /// Reads the list of tags due next, on the same terms, but with the bar hidden too.
    pub(crate) fn tick_tags(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        let from = self.config_ts.looks.look(now, loop_ms());
        self.config_ts.tags_at = None;
        let Some((at, title)) = self.model.tags_next(now) else { return };
        // The first of a text is not held by a window out of sight: a task may start of its own.
        let (at, title, first) = (at.max(from), title.to_string(), at == 0);
        // SAFETY: GPUI's own view, on the main thread.
        if !first && !crate::ns_view(window).is_some_and(|view| unsafe { ottospace_mac::window::visible(view) }) {
            return;
        }
        if at > now {
            self.config_ts.tags_at = Some(at);
        } else if !first && ottospace_mac::window::screen_locked() {
            self.config_ts.looks.wait(now + LOCKED_MS);
            self.config_ts.tags_at = Some(now + LOCKED_MS);
        } else {
            self.dispatch(Action::ConfigTs(Step::TagsRead { title }), Origin::System, window, cx);
        }
    }

    /// Each place's width with its gap, for `status_bar::fit`.
    pub(crate) fn item_widths(&self, window: &Window) -> [f32; MOST] {
        let mut all = [0.; MOST];
        for (width, place) in all.iter_mut().zip(self.model.status_items(now_ms())) {
            *width = place_width(&place, window) + GAP;
        }
        all
    }

    pub(crate) fn item_segments(&self, hidden: usize, window: &Window, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let places = self.model.status_items(now_ms());
        let shown = places.len().saturating_sub(hidden);
        places.iter().take(shown).enumerate().map(|(at, place)| self.item_segment(at, place, window, cx)).collect()
    }

    fn item_segment(&self, at: usize, place: &Place, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let color = match place.tone() {
            Some(Tone::Error) => theme::ERROR,
            Some(Tone::Warning) => theme::WARNING,
            Some(Tone::Dim) | None => theme::MUTED,
        };
        let dim = place.dim || place.tone() == Some(Tone::Dim);
        let tip = place.hover(|ms| ottospace_core::calendar::clock(ms, crate::calendar::zone_offset(ms)));
        let icon = place.item.and_then(|item| item.icon).map(icon_of);
        let icon = icon.map(|path| svg().path(path).size(px(12.)).flex_none().text_color(rgb(color)));
        let id = place.own.id.clone();
        div()
            .id(("status-item", at))
            .relative()
            .flex_none()
            .w(px(place_width(place, window)))
            .h_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_color(rgb(color))
            .when(dim, |d| d.opacity(0.55))
            .children(icon)
            .child(cut_text(place.text().to_string()))
            .child(crate::mark(&self.marks, crate::Mark::StatusItem(at)))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .when(place.waits || place.opens(), |d| {
                // The item drawn: another in its place by the click is not the one clicked.
                d.cursor_pointer().child(self.controls.mark(control(at))).on_click(cx.listener(
                    move |this, e: &gpui::ClickEvent, window, cx| {
                        let axis = if e.modifiers().shift { Axis::Down } else { Axis::Right };
                        this.dispatch(
                            Action::ConfigTs(Step::ItemClick { id: id.clone(), axis }),
                            this.input,
                            window,
                            cx,
                        );
                        cx.notify();
                    },
                ))
            })
    }

    /// A sneak label's click on the item at `at`.
    pub(crate) fn click_status_item(&mut self, at: usize, window: &Window, cx: &mut Context<Self>) {
        let id = self.model.status_items(now_ms()).get(at).map(|place| place.own.id.clone());
        if let Some(id) = id {
            self.dispatch(Action::ConfigTs(Step::ItemClick { id, axis: Axis::Right }), self.input, window, cx);
        }
    }

    /// The items as the state gives them, never a word of theirs: how often each is read, whether it waits for the user,
    /// was read, failed, is dimmed, a click opens something, and where it was drawn.
    /// The lists of tags as the state gives them: no title and no name.
    pub(crate) fn tag_lists_json(&self) -> serde_json::Value {
        let list = |(waits, read, failed)| serde_json::json!({ "waits": waits, "read": read, "failed": failed });
        self.model.tag_lists().into_iter().map(list).collect()
    }

    pub(crate) fn status_items_json(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let item = |(at, place): (usize, Place)| {
            let drawn = marks.get(&crate::Mark::StatusItem(at)).copied().map(rect);
            serde_json::json!({ "every_ms": place.own.every, "waits": place.waits, "read": place.read.is_some(),
                "failed": place.failed.is_some(), "dim": place.dim, "opens": place.opens(), "rect": drawn })
        };
        self.model.status_items(now_ms()).into_iter().enumerate().map(item).collect()
    }
}
